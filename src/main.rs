mod building;
mod cache;
mod country;
mod facades;
mod geometry;
mod glb;
mod grid;
mod http;
mod mesh;
mod outlines;
mod photo;
mod ply;
mod range_reader;
mod relief;
mod roofing;
mod roofs;
mod scene;
mod stand_in;
mod trees;

use building::Building;
use clap::Parser;
use country::{Country, Place};
use image::{RgbImage, imageops};
use mesh::{Horizon, Mesh, Provenance};
use relief::Relief;
use scene::{Area, ColoredPoint, LidarPoint};
use serde_json::{Value, json};
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

type Points = ply::Writer<BufWriter<fs::File>>;

const PHOTO_RESOLUTION: f64 = 0.2;
const STAND_IN_TERRAIN_CELL: f64 = 1.0;
const TILE_MARGIN: f64 = 50.0;
const ONE_PIECE_MAX_RADIUS: f64 = 500.0;
const ROUGH_PHOTO_SHRINK: u32 = 5;
const CITY_POINTS_PER_SQUARE_METER: f64 = 35.0;

#[derive(Parser)]
#[command(
    version,
    about = "Turns an address into a textured 3D scene of the place from open geographic data"
)]
struct Args {
    /// Address or place, for example "place du capitole toulouse"
    address: String,
    /// Country whose open data sources to use
    #[arg(long, default_value = "fr")]
    country: String,
    /// Half the side of the square kept around the address, in meters
    #[arg(long, default_value_t = 100.0)]
    radius: f64,
    /// PLY point cloud to write, res/<address>.ply by default; the GLB mesh goes next to it
    #[arg(short, long)]
    output: Option<PathBuf>,
    /// Night scene for the GLB: dark streets and roofs, some windows lit, lamp posts glowing
    #[arg(long)]
    night: bool,
    /// Winter scene for the GLB: snow on the ground, roofs and trees
    #[arg(long)]
    winter: bool,
    /// Leave out the low-detail landscape that otherwise stretches one radius beyond the scene on every side
    #[arg(long)]
    no_horizon: bool,
    /// Build and write the scene tile by tile, with a scene.json the viewer loads progressively,
    /// instead of one GLB; chosen on its own above a 500 m radius, which does not fit in memory at once
    #[arg(long)]
    tiles: bool,
    /// Side of a tile with --tiles, in meters, a multiple of 10
    #[arg(long, default_value_t = 200.0)]
    tile_size: f64,
    /// Cover the roofs with a clean texture of their material (clay tiles, slate, zinc, flat or green),
    /// tinted with their color on the photo, instead of the aerial photo itself
    #[arg(long)]
    roof_textures: bool,
    /// Download everything again instead of reusing what earlier runs kept
    /// (kept in $OPENSCAPE_CACHE, or the user cache folder under openscape)
    #[arg(long)]
    no_cache: bool,
}

struct Part {
    mesh: Mesh,
    photo: RgbImage,
    points: Vec<ColoredPoint>,
    relief: Relief,
}

fn main() -> Result<()> {
    let args = Args::parse();
    if let Some(folder) = cache::open(!args.no_cache) {
        println!("downloads kept in {}", folder.display());
    }
    let country = country::named(&args.country)?;
    run(country.as_ref(), &args)
}

fn run(country: &dyn Country, args: &Args) -> Result<()> {
    let started = Instant::now();
    if args.tile_size < 10.0 || args.tile_size % 10.0 != 0.0 {
        return Err("--tile-size must be a multiple of 10 meters".into());
    }
    let place = country.locate(&args.address)?;
    println!(
        "{} ({} {:.0}, {:.0})",
        place.label,
        country.coordinates(),
        place.x,
        place.y
    );
    let area = Area::around(place.x, place.y, args.radius);

    let output = args
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from("res").join(format!("{}.ply", file_name(&place.label))));
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let night = if args.night { "-night" } else { "" };
    let winter = if args.winter { "-winter" } else { "" };
    let name = format!("{stem}{night}{winter}");

    let tiles = args.tiles || args.radius > ONE_PIECE_MAX_RADIUS;
    if tiles && !args.tiles {
        println!(
            "radius {:.0} m: built tile by tile, as with --tiles, since in one piece it would not fit in memory",
            args.radius
        );
    }
    let side = 2.0 * args.radius;
    let in_tiles = if tiles {
        let across = (side / args.tile_size).ceil().max(1.0);
        format!(", {:.0} tiles of {:.0} m", across * across, args.tile_size)
    } else {
        String::new()
    };
    println!(
        "{side:.0} m square: about {:.1} million LiDAR points in a city center, fewer in the countryside{in_tiles}",
        CITY_POINTS_PER_SQUARE_METER * side * side / 1e6
    );
    let mut points = ply::Writer::create(&output, country.credit())?;
    let written = if tiles {
        let folder = output.with_file_name(format!("{name}.tiles"));
        let count = write_tiles(country, args, &place, &area, &folder, &mut points)?;
        format!("{count} tiles in {}", folder.display())
    } else {
        let glb_output = output.with_file_name(format!("{name}.glb"));
        write_scene(country, args, &place, &area, &glb_output, &mut points)?;
        format!("{} (mesh)", glb_output.display())
    };
    points.finish()?;
    println!("wrote {} (points) and {written}", output.display());
    println!("done in {:.0} s", started.elapsed().as_secs_f64());
    Ok(())
}

fn timed<T>(step: &str, work: impl FnOnce() -> T) -> T {
    let started = Instant::now();
    let done = work();
    println!("  {step}: {:.1} s", started.elapsed().as_secs_f64());
    done
}

fn write_scene(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    path: &Path,
    points: &mut Points,
) -> Result<()> {
    let Part {
        mut mesh,
        photo,
        points: colored,
        ..
    } = make_part(country, args, place, area, &Area::EVERYWHERE, None)?;
    points.add(&colored)?;
    if !args.no_horizon {
        mesh.horizon = timed("landscape", || landscape(country, args, place, area, mesh.origin));
    }
    let photo = set_time_and_season(&mut mesh, photo, args);
    timed("GLB", || glb::write(path, &mesh, &photo))?;
    Ok(())
}

fn write_tiles(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    folder: &Path,
    points: &mut Points,
) -> Result<usize> {
    fs::create_dir_all(folder)?;
    let size = args.tile_size;
    let across = ((area.max_x - area.min_x) / size).ceil().max(1.0) as usize;
    let down = ((area.max_y - area.min_y) / size).ceil().max(1.0) as usize;
    let corner = |column: usize, row: usize| {
        [
            area.min_x + column as f64 * size,
            area.min_y + row as f64 * size,
        ]
    };
    let mut order: Vec<[usize; 2]> = (0..down)
        .flat_map(|row| (0..across).map(move |column| [column, row]))
        .collect();
    order.sort_by(|&[a_column, a_row], &[b_column, b_row]| {
        let distance = |[x, y]: [f64; 2]| (x + size / 2.0 - place.x).hypot(y + size / 2.0 - place.y);
        distance(corner(a_column, a_row)).total_cmp(&distance(corner(b_column, b_row)))
    });

    let mut lowest = None;
    let mut listed = Vec::new();
    for (done, &[column, row]) in order.iter().enumerate() {
        println!("tile {} of {} ({column}, {row})", done + 1, order.len());
        let low = corner(column, row);
        let high = [
            (low[0] + size).min(area.max_x),
            (low[1] + size).min(area.max_y),
        ];
        let keep = Area {
            min_x: if column == 0 { f64::NEG_INFINITY } else { low[0] },
            min_y: if row == 0 { f64::NEG_INFINITY } else { low[1] },
            max_x: if column + 1 == across { f64::INFINITY } else { high[0] },
            max_y: if row + 1 == down { f64::INFINITY } else { high[1] },
        };
        let reach = Area {
            min_x: (low[0] - TILE_MARGIN).max(area.min_x),
            min_y: (low[1] - TILE_MARGIN).max(area.min_y),
            max_x: (high[0] + TILE_MARGIN).min(area.max_x),
            max_y: (high[1] + TILE_MARGIN).min(area.max_y),
        };
        let Part {
            mut mesh,
            photo,
            points: colored,
            relief,
        } = make_part(country, args, place, &reach, &keep, lowest)?;
        lowest = Some(mesh.origin[2]);
        points.add(&colored)?;
        let square = Area {
            min_x: low[0],
            min_y: low[1],
            max_x: high[0],
            max_y: high[1],
        };
        let mut rough = mesh::rough(&relief, &reach, &square, mesh.origin);
        drop(relief);
        rough.provenance = mesh.provenance.clone();
        let small = imageops::resize(
            &photo,
            (photo.width() / ROUGH_PHOTO_SHRINK).max(1),
            (photo.height() / ROUGH_PHOTO_SHRINK).max(1),
            imageops::FilterType::Triangle,
        );
        let small = set_time_and_season(&mut rough, small, args);
        let rough_file = format!("tile_{column}_{row}.rough.glb");
        glb::write(&folder.join(&rough_file), &rough, &small)?;
        let photo = set_time_and_season(&mut mesh, photo, args);
        let file = format!("tile_{column}_{row}.glb");
        glb::write(&folder.join(&file), &mesh, &photo)?;
        let center = [
            ((low[0] + high[0]) / 2.0 - place.x) as f32,
            ((low[1] + high[1]) / 2.0 - place.y) as f32,
        ];
        listed.push(json!({ "file": file, "rough": rough_file, "center": center, "size": size }));
    }

    let origin = [place.x, place.y, lowest.unwrap_or_default()];
    let provenance = provenance(country);
    let horizon = if args.no_horizon {
        None
    } else {
        landscape(country, args, place, area, origin)
    };
    let horizon_file = match horizon {
        Some(horizon) => {
            let mut around = Mesh {
                horizon: Some(horizon),
                origin,
                provenance: provenance.clone(),
                ..Mesh::default()
            };
            let no_photo = set_time_and_season(&mut around, RgbImage::new(1, 1), args);
            glb::write(&folder.join("horizon.glb"), &around, &no_photo)?;
            json!("horizon.glb")
        }
        None => Value::Null,
    };
    let count = listed.len();
    let manifest = json!({
        "tiles": listed,
        "horizon": horizon_file,
        "night": args.night,
        "winter": args.winter,
        "country": provenance.country,
        "coordinates": provenance.coordinates,
        "origin": [origin[0], origin[1]],
        "lowest": origin[2],
        "latitude": place.latitude,
        "longitude": place.longitude,
    });
    fs::write(
        folder.join("scene.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    Ok(count)
}

fn make_part(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    keep: &Area,
    lowest: Option<f64>,
) -> Result<Part> {
    let buildings = timed("building outlines", || {
        or_nothing(
            country.buildings(area),
            "no building outlines, one facade color for all",
        )
    });
    println!("{} building outlines", buildings.len());
    let points = timed("LiDAR points", || read_points(country, area, &buildings))?;
    report_points(&points);

    let photo = timed("aerial photo", || {
        country
            .aerial_photo(area, PHOTO_RESOLUTION)
            .map(|photo| photo::lift_shadows(&photo))
    })?;
    let water = or_nothing(country.water(area), "no water outlines");
    println!("{} water surfaces", water.len());
    let streets = or_nothing(country.streets(area), "no street names");
    let railways = or_nothing(country.railways(area), "no railways");
    let relief = timed("relief and roofs", || {
        let mut relief = Relief::measure(&points, &photo, &buildings, area);
        relief.lay_water(&water);
        relief
    });
    report_relief(&relief);

    let origin = [place.x, place.y, lowest.unwrap_or(relief.lowest)];
    let colored = scene::colorize(&points, &photo, area, &relief, origin)
        .into_iter()
        .zip(&points)
        .filter(|(_, point)| keep.contains(point.position[0], point.position[1]))
        .map(|(colored, _)| colored)
        .collect();
    let mut mesh = timed("mesh", || {
        mesh::build(
            &relief,
            &photo,
            &buildings,
            area,
            origin,
            keep,
            args.roof_textures,
        )
    });
    mesh.streets = mesh::street_lines(&streets, &relief, origin, keep);
    mesh.railways = mesh::rail_lines(&railways, &relief, origin, keep);
    mesh.waters = mesh::water_surfaces(&relief, origin, keep);
    mesh.latitude = place.latitude;
    mesh.longitude = place.longitude;
    mesh.provenance = provenance(country);
    Ok(Part {
        mesh,
        photo,
        points: colored,
        relief,
    })
}

fn set_time_and_season(mesh: &mut Mesh, photo: RgbImage, args: &Args) -> RgbImage {
    if args.night {
        mesh.turn_to_night();
    }
    if args.winter {
        mesh.turn_to_winter();
        photo::snow(&photo)
    } else {
        photo
    }
}

fn provenance(country: &dyn Country) -> Provenance {
    Provenance {
        country: country.code().to_string(),
        coordinates: country.coordinates().to_string(),
        credit: country.credit().to_string(),
    }
}

fn or_nothing<T>(found: Result<Vec<T>>, warning: &str) -> Vec<T> {
    found.unwrap_or_else(|error| {
        println!("{warning}: {error}");
        Vec::new()
    })
}

fn read_points(
    country: &dyn Country,
    area: &Area,
    buildings: &[Building],
) -> Result<Vec<LidarPoint>> {
    let mut points = country.lidar(area)?;
    if points.is_empty() {
        println!(
            "no LiDAR here yet: ground from the terrain model, buildings raised to their recorded height \
             with flat roofs, trees sown in the woods"
        );
        let terrain = country.terrain(area, STAND_IN_TERRAIN_CELL)?;
        let vegetation = or_nothing(country.vegetation(area), "no vegetation outlines");
        points = stand_in::points(area, &terrain, buildings, &vegetation);
    }
    if points.is_empty() {
        return Err("no point at all in this area".into());
    }
    Ok(points)
}

fn report_points(points: &[LidarPoint]) {
    let share = |classes: &[u8]| {
        points
            .iter()
            .filter(|point| classes.contains(&point.class))
            .count()
            * 100
            / points.len()
    };
    println!(
        "{} points: ground {}%, buildings {}%, vegetation {}%",
        points.len(),
        share(&[2]),
        share(&[6]),
        share(&[3, 4, 5])
    );
}

fn report_relief(relief: &Relief) {
    let [lean_east, lean_north] = relief.lean;
    println!(
        "roofs lean {lean_east:.2} m east and {lean_north:.2} m north per meter of height on the photo"
    );
    let [red, green, blue] = relief.facade;
    let colored = relief
        .building_facades
        .iter()
        .filter(|facade| facade.is_some())
        .count();
    println!(
        "facade color, median of the walls the photo shows: rgb({red:.0}, {green:.0}, {blue:.0}), \
         {colored} buildings with their own"
    );
    println!(
        "{} lamp posts, {} chimney stacks",
        relief.lamps.len(),
        relief.chimneys.len()
    );
}

fn landscape(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    origin: [f64; 3],
) -> Option<Horizon> {
    let radius = args.radius;
    println!("downloading the landscape {radius:.0} m around");
    let wide = Area::around(place.x, place.y, 2.0 * radius);
    let side = 4.0 * radius;
    let terrain_cell = (side / 160.0).clamp(1.0, 25.0);
    let photo_resolution = (side / 2000.0).clamp(1.0, 5.0);
    let landscape = country.terrain(&wide, terrain_cell).and_then(|terrain| {
        Ok((
            terrain,
            photo::lift_shadows(&country.aerial_photo(&wide, photo_resolution)?),
        ))
    });
    match landscape {
        Ok((terrain, photo)) => {
            let photo = if args.winter {
                photo::snow(&photo)
            } else {
                photo
            };
            Some(mesh::horizon(&wide, &terrain, photo, area, origin))
        }
        Err(error) => {
            println!("no landscape around: {error}");
            None
        }
    }
}

fn file_name(label: &str) -> String {
    label
        .to_lowercase()
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::country::testland::{self, Testland};

    fn args(folder: &Path, tiles: bool) -> Args {
        Args {
            address: "testland square".to_string(),
            country: "testland".to_string(),
            radius: 60.0,
            output: Some(folder.join("scene.ply")),
            night: false,
            winter: false,
            no_horizon: false,
            tiles,
            tile_size: 50.0,
            roof_textures: true,
            no_cache: true,
        }
    }

    fn empty_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("openscape-test-{name}"));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn glb_json(path: &Path) -> Value {
        let bytes = fs::read(path).unwrap();
        let length = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
        serde_json::from_slice(&bytes[20..20 + length]).unwrap()
    }

    fn buildings_in(glb: &Value) -> usize {
        glb["scenes"][0]["extras"]["buildings"]
            .as_array()
            .unwrap()
            .len()
    }

    fn announced_points(ply: &Path) -> usize {
        let bytes = fs::read(ply).unwrap();
        let header = String::from_utf8_lossy(&bytes[..bytes.len().min(1000)]).into_owned();
        header
            .lines()
            .find_map(|line| line.strip_prefix("element vertex "))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }

    fn testland_points() -> usize {
        let area = Area::around(testland::CENTER[0], testland::CENTER[1], 60.0);
        Testland.lidar(&area).unwrap().len()
    }

    #[test]
    fn an_address_becomes_a_point_cloud_and_a_scene_with_every_building_and_the_landscape() {
        let folder = empty_folder("scene");

        run(&Testland, &args(&folder, false)).unwrap();

        let glb = glb_json(&folder.join("scene.glb"));
        assert_eq!(buildings_in(&glb), testland::building_count());
        let nodes: Vec<&str> = glb["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["name"].as_str().unwrap())
            .collect();
        assert_eq!(nodes, ["scene", "landscape"]);
        assert_eq!(glb["asset"]["copyright"], "Testland open data");
        let extras = &glb["scenes"][0]["extras"];
        assert_eq!(extras["streets"][0]["name"], testland::STREET);
        assert_eq!(extras["railways"][0]["nature"], "Tramway");
        assert_eq!(extras["water"].as_array().unwrap().len(), 1);
        assert_eq!(extras["latitude"], testland::LATITUDE);
        assert_eq!(announced_points(&folder.join("scene.ply")), testland_points());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_scene_built_tile_by_tile_holds_every_building_and_every_point_exactly_once() {
        let folder = empty_folder("tiles");

        run(&Testland, &args(&folder, true)).unwrap();

        let tiles_folder = folder.join("scene.tiles");
        let manifest: Value =
            serde_json::from_str(&fs::read_to_string(tiles_folder.join("scene.json")).unwrap())
                .unwrap();
        let tiles = manifest["tiles"].as_array().unwrap();
        assert_eq!(tiles.len(), 9);
        let buildings: usize = tiles
            .iter()
            .map(|tile| buildings_in(&glb_json(&tiles_folder.join(tile["file"].as_str().unwrap()))))
            .sum();
        assert_eq!(buildings, testland::building_count());
        let overlays = |kind: &str| -> usize {
            tiles
                .iter()
                .map(|tile| {
                    glb_json(&tiles_folder.join(tile["file"].as_str().unwrap()))["scenes"][0]
                        ["extras"][kind]
                        .as_array()
                        .unwrap()
                        .len()
                })
                .sum()
        };
        assert_eq!(overlays("streets"), 1);
        assert_eq!(overlays("railways"), 1);
        assert_eq!(overlays("water"), 1);
        assert_eq!(manifest["horizon"], "horizon.glb");
        assert!(tiles_folder.join("horizon.glb").exists());
        assert!(tiles.iter().all(|tile| {
            let rough = glb_json(&tiles_folder.join(tile["rough"].as_str().unwrap()));
            rough["nodes"][0]["name"] == "scene" && buildings_in(&rough) == 0
        }));
        assert_eq!(announced_points(&folder.join("scene.ply")), testland_points());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_tile_size_that_is_not_a_multiple_of_10_meters_is_refused() {
        let folder = empty_folder("tile-size");
        let mut args = args(&folder, true);
        args.tile_size = 125.0;

        assert!(run(&Testland, &args).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_result_file_is_named_after_the_address() {
        assert_eq!(
            file_name("Place du Capitole 31000 Toulouse"),
            "place-du-capitole-31000-toulouse"
        );
    }
}
