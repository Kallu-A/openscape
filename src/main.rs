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
mod prices;
mod records;
mod ply;
mod progress;
mod range_reader;
mod relief;
mod roofing;
mod roofs;
mod scene;
mod solar;
mod stand_in;
mod trees;

use building::Building;
use clap::Parser;
use country::{Country, Facts, Place, Sale};
use image::{RgbImage, imageops};
use mesh::{Horizon, Mesh, Provenance};
use progress::{grouped, step};
use relief::Relief;
use scene::{Area, ColoredPoint, LidarPoint};
use serde_json::{Value, json};
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

type Points = ply::Writer<BufWriter<fs::File>>;

const PHOTO_RESOLUTION: f64 = 0.2;
const OLD_PHOTO_RESOLUTION: f64 = 0.5;
const STAND_IN_TERRAIN_CELL: f64 = 1.0;
const TILE_MARGIN: f64 = 50.0;
const ONE_PIECE_MAX_RADIUS: f64 = 500.0;
const ROUGH_PHOTO_SHRINK: u32 = 5;
const CITY_POINTS_PER_SQUARE_METER: f64 = 35.0;
const SHARE_ADDRESS: u64 = 1;
const SHARE_BUILDINGS: u64 = 3;
const SHARE_LIDAR: u64 = 30;
const SHARE_PHOTO: u64 = 20;
const SHARE_OVERLAYS: u64 = 4;
const SHARE_RELIEF: u64 = 20;
const SHARE_MESH: u64 = 15;
const SHARE_SOLAR: u64 = 6;
const SHARE_SALES: u64 = 3;
const SHARE_RECORDS: u64 = 3;
const SHARE_OLD_PHOTOS: u64 = 8;
const SHARE_WRITING: u64 = 8;
const SHARE_LANDSCAPE: u64 = 6;
const LONGEST_FILE_NAME: usize = 80;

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
    /// Also keep the aerial photos of the past (France: 1950-1965, 1965-1980, 1980-1995;
    /// Switzerland: 1946), which the viewer can lay on the scene instead of today's
    #[arg(long)]
    history: bool,
    /// Export for game engines: a plain glTF without the compression extensions, and next to it
    /// <name>.collision.glb, a light mesh of the ground and buildings to use as a collider
    #[arg(long)]
    game: bool,
    /// Bare walls: facades in their material and color, without windows, doors or shop fronts
    #[arg(long)]
    no_windows: bool,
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
    tally: Tally,
}

#[derive(Default)]
struct Tally {
    points: usize,
    ground: usize,
    built: usize,
    vegetation: usize,
    buildings: usize,
    streets: usize,
    railways: usize,
    waters: usize,
    trees: usize,
    lamps: usize,
    sales: usize,
    priced: usize,
    dated: usize,
    labeled: usize,
    stand_in: bool,
}

impl Tally {
    fn add(&mut self, other: Tally) {
        self.points += other.points;
        self.ground += other.ground;
        self.built += other.built;
        self.vegetation += other.vegetation;
        self.buildings += other.buildings;
        self.streets += other.streets;
        self.railways += other.railways;
        self.waters += other.waters;
        self.trees += other.trees;
        self.lamps += other.lamps;
        self.sales += other.sales;
        self.priced += other.priced;
        self.dated += other.dated;
        self.labeled += other.labeled;
        self.stand_in |= other.stand_in;
    }
}

fn main() -> ExitCode {
    let args = Args::parse();
    cache::open(!args.no_cache);
    match country::named(&args.country).and_then(|country| run(country.as_ref(), &args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            progress::fail(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

fn run(country: &dyn Country, args: &Args) -> Result<()> {
    let started = Instant::now();
    if args.tile_size < 10.0 || args.tile_size % 10.0 != 0.0 {
        return Err("--tile-size must be a multiple of 10 meters".into());
    }
    progress::title(&format!("openscape {}", env!("CARGO_PKG_VERSION")));
    let tiles = args.tiles || args.radius > ONE_PIECE_MAX_RADIUS;
    let side = 2.0 * args.radius;
    let across = (side / args.tile_size).ceil().max(1.0);
    let parts = if tiles { (across * across) as u64 } else { 1 };
    let per_part = SHARE_BUILDINGS
        + SHARE_LIDAR
        + SHARE_PHOTO
        + SHARE_OVERLAYS
        + SHARE_RELIEF
        + SHARE_MESH
        + SHARE_SOLAR
        + SHARE_RECORDS
        + (if args.history { SHARE_OLD_PHOTOS } else { 0 })
        + SHARE_WRITING;
    let landscape_share = if args.no_horizon { 0 } else { SHARE_LANDSCAPE };
    let settled = if tiles {
        SHARE_ADDRESS + SHARE_SALES + per_part
    } else {
        SHARE_ADDRESS + SHARE_SALES + SHARE_BUILDINGS + SHARE_LIDAR
    };
    progress::plan(SHARE_ADDRESS + SHARE_SALES + parts * per_part + landscape_share, settled);
    let place = step("finding the address", SHARE_ADDRESS, || {
        country.locate(&args.address)
    })?;
    progress::note(&format!(
        "{}, {} {:.0}, {:.0}",
        place.label,
        country.coordinates(),
        place.x,
        place.y
    ));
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

    let in_tiles = if tiles {
        format!(", {:.0} tiles of {:.0} m", across * across, args.tile_size)
    } else {
        String::new()
    };
    progress::note(&format!(
        "{side:.0} x {side:.0} m, about {:.1} million LiDAR points in a city center{in_tiles}",
        CITY_POINTS_PER_SQUARE_METER * side * side / 1e6
    ));
    if tiles && !args.tiles {
        progress::note("built tile by tile, as with --tiles: in one piece it would not fit in memory");
    }

    let sales = step("property sales", SHARE_SALES, || {
        Ok(or_nothing(country.sales(&area), "no property sales"))
    })?;
    let mut points = ply::Writer::create(&output, country.credit())?;
    let (tally, mesh_output, mesh_use) = if tiles {
        let folder = output.with_file_name(format!("{name}.tiles"));
        let (count, tally) = write_tiles(country, args, &place, &area, &sales, &folder, &mut points)?;
        (tally, folder, format!("{count} tiles, open the folder in the viewer"))
    } else {
        let glb_output = output.with_file_name(format!("{name}.glb"));
        let tally = write_scene(country, args, &place, &area, &sales, &glb_output, &mut points)?;
        (tally, glb_output, "mesh, for the viewer and game engines".to_string())
    };
    points.finish()?;
    progress::finish_plan();
    let mut files = vec![(output, "points, for point cloud tools".to_string())];
    if args.game && !tiles {
        files.push((mesh_output.with_extension("collision.glb"), "collision mesh, for game engines".to_string()));
    }
    files.insert(1, (mesh_output, mesh_use));
    report(country, args, &place, &tally, started.elapsed(), files);
    Ok(())
}

fn report(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    tally: &Tally,
    took: Duration,
    files: Vec<(PathBuf, String)>,
) {
    let share = |count: usize| count * 100 / tally.points.max(1);
    let stand_in = if tally.stand_in {
        ", partly stand-in points where the LiDAR survey does not reach yet"
    } else {
        ""
    };
    let (downloaded, reused) = cache::traffic();
    let downloads = if reused > 0 {
        format!(
            "{} downloaded, {} reused from the cache",
            progress::megabytes(downloaded),
            progress::megabytes(reused)
        )
    } else {
        format!("{} downloaded", progress::megabytes(downloaded))
    };
    let options: Vec<&str> = [
        (args.night, "night"),
        (args.winter, "winter"),
        (args.roof_textures, "roof textures"),
        (args.history, "photos of the past"),
        (args.game, "game export"),
        (args.no_windows, "bare walls"),
        (args.no_horizon, "no landscape"),
    ]
    .iter()
    .filter(|(chosen, _)| *chosen)
    .map(|(_, option)| *option)
    .collect();
    let mut rows = vec![
        (
            "Place",
            format!(
                "{} ({:.4}, {:.4})",
                place.label, place.latitude, place.longitude
            ),
        ),
        (
            "Square",
            format!(
                "{0:.0} x {0:.0} m around {1} {2:.0}, {3:.0}",
                2.0 * args.radius,
                country.coordinates(),
                place.x,
                place.y
            ),
        ),
        (
            "Points",
            format!(
                "{}: ground {}%, buildings {}%, vegetation {}%{stand_in}",
                grouped(tally.points),
                share(tally.ground),
                share(tally.built),
                share(tally.vegetation)
            ),
        ),
        ("Buildings", grouped(tally.buildings)),
        (
            "Around",
            [
                counted(tally.streets, "named street"),
                counted(tally.railways, "railway"),
                counted(tally.waters, "water surface"),
                counted(tally.trees, "tree"),
                counted(tally.lamps, "lamp post"),
            ]
            .join(", "),
        ),
        ("Downloads", downloads),
        ("Time", progress::duration(took)),
    ];
    if tally.sales > 0 {
        rows.push((
            "Prices",
            format!(
                "{} on {}",
                counted(tally.sales, "home sale"),
                counted(tally.priced, "building")
            ),
        ));
    }
    if tally.dated + tally.labeled > 0 {
        rows.push((
            "Records",
            format!(
                "{} with a construction year, {} with an energy label",
                counted(tally.dated, "building"),
                tally.labeled
            ),
        ));
    }
    if !options.is_empty() {
        rows.push(("Options", options.join(", ")));
    }
    let files: Vec<(String, u64, String)> = files
        .into_iter()
        .map(|(path, what)| (path.display().to_string(), size_of(&path), what))
        .collect();
    progress::title("Done");
    progress::recap(&rows, &files);
}

fn counted(count: usize, thing: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{} {thing}{plural}", grouped(count))
}

fn size_of(path: &Path) -> u64 {
    match fs::read_dir(path) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok()?.metadata().ok())
            .map(|metadata| metadata.len())
            .sum(),
        Err(_) => fs::metadata(path).map_or(0, |metadata| metadata.len()),
    }
}

fn write_scene(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    sales: &[Sale],
    path: &Path,
    points: &mut Points,
) -> Result<Tally> {
    let Part {
        mut mesh,
        photo,
        points: colored,
        tally,
        ..
    } = make_part(country, args, place, area, sales, &Area::EVERYWHERE, None)?;
    points.add(&colored)?;
    if !args.no_horizon {
        mesh.horizon = step("landscape around", SHARE_LANDSCAPE, || {
            Ok(landscape(country, args, place, area, mesh.origin))
        })?;
    }
    let photo = set_time_and_season(&mut mesh, photo, args);
    step("writing the GLB", SHARE_WRITING, || {
        glb::write(path, &mesh, &photo, args.game)?;
        if args.game {
            glb::write_collision(&path.with_extension("collision.glb"), &mesh)?;
        }
        Ok(())
    })?;
    Ok(tally)
}

fn write_tiles(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    sales: &[Sale],
    folder: &Path,
    points: &mut Points,
) -> Result<(usize, Tally)> {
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

    progress::start_tiles(order.len() as u64);
    let mut lowest = None;
    let mut listed = Vec::new();
    let mut total = Tally::default();
    for &[column, row] in &order {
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
            tally,
        } = make_part(country, args, place, &reach, sales, &keep, lowest)?;
        total.add(tally);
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
        let photo = set_time_and_season(&mut mesh, photo, args);
        let rough_file = format!("tile_{column}_{row}.rough.glb");
        let file = format!("tile_{column}_{row}.glb");
        step("writing the tile", SHARE_WRITING, || {
            glb::write(&folder.join(&rough_file), &rough, &small, args.game)?;
            glb::write(&folder.join(&file), &mesh, &photo, args.game)?;
            if args.game {
                glb::write_collision(&folder.join(format!("tile_{column}_{row}.collision.glb")), &mesh)?;
            }
            Ok(())
        })?;
        let center = [
            ((low[0] + high[0]) / 2.0 - place.x) as f32,
            ((low[1] + high[1]) / 2.0 - place.y) as f32,
        ];
        listed.push(json!({ "file": file, "rough": rough_file, "center": center, "size": size }));
        progress::tile_done();
    }
    progress::finish_tiles();

    let origin = [place.x, place.y, lowest.unwrap_or_default()];
    let provenance = provenance(country);
    let horizon = if args.no_horizon {
        None
    } else {
        step("landscape around", SHARE_LANDSCAPE, || {
            Ok(landscape(country, args, place, area, origin))
        })?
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
            glb::write(&folder.join("horizon.glb"), &around, &no_photo, args.game)?;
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
    Ok((count, total))
}

fn make_part(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    sales: &[Sale],
    keep: &Area,
    lowest: Option<f64>,
) -> Result<Part> {
    let buildings = step("building outlines", SHARE_BUILDINGS, || {
        Ok(or_nothing(
            country.buildings(area),
            "no building outlines, one facade color for all",
        ))
    })?;
    let (points, stand_in) = step("LiDAR points", SHARE_LIDAR, || {
        read_points(country, area, &buildings)
    })?;
    let photo = step("aerial photo", SHARE_PHOTO, || {
        Ok(photo::lift_shadows(
            &country.aerial_photo(area, PHOTO_RESOLUTION)?,
        ))
    })?;
    let (water, streets, railways) = step("water, streets and railways", SHARE_OVERLAYS, || {
        Ok((
            or_nothing(country.water(area), "no water outlines"),
            or_nothing(country.streets(area), "no street names"),
            or_nothing(country.railways(area), "no railways"),
        ))
    })?;
    let relief = step("relief and roofs", SHARE_RELIEF, || {
        let mut relief = Relief::measure(&points, &photo, &buildings, area);
        relief.flatten_vehicles(&streets);
        relief.lay_water(&water);
        Ok(relief)
    })?;

    let nearby: Vec<Sale> = sales
        .iter()
        .filter(|sale| area.contains(sale.position[0], sale.position[1]))
        .copied()
        .collect();
    let prices = prices::by_building(&nearby, &buildings);
    let records = step("building records", SHARE_RECORDS, || {
        let records = or_nothing(country.records(area), "no building records");
        Ok(records::by_building(&records, &buildings))
    })?;
    let old_photos = if args.history {
        step("aerial photos of the past", SHARE_OLD_PHOTOS, || {
            Ok(or_nothing(
                country.old_photos(area, OLD_PHOTO_RESOLUTION),
                "no aerial photos of the past",
            ))
        })?
    } else {
        Vec::new()
    };
    let solar = step("solar potential of the roofs", SHARE_SOLAR, || {
        Ok(solar::measure(&relief, place.latitude, buildings.len()))
    })?;

    let origin = [place.x, place.y, lowest.unwrap_or(relief.lowest)];
    let mut tally = Tally {
        stand_in,
        ..Tally::default()
    };
    let (colored, mut mesh) = step("colors and mesh", SHARE_MESH, || {
        let colored: Vec<ColoredPoint> = scene::colorize(&points, &photo, area, &relief, origin)
            .into_iter()
            .zip(&points)
            .filter(|(_, point)| keep.contains(point.position[0], point.position[1]))
            .map(|(colored, point)| {
                tally.points += 1;
                match point.class {
                    2 => tally.ground += 1,
                    6 => tally.built += 1,
                    3..=5 => tally.vegetation += 1,
                    _ => {}
                }
                colored
            })
            .collect();
        let mut mesh = mesh::build(
            &relief,
            &photo,
            &buildings,
            area,
            origin,
            keep,
            args.roof_textures,
        );
        if args.no_windows {
            mesh::without_openings(&mut mesh);
        }
        Ok((colored, mesh))
    })?;
    let within = Area {
        min_x: area.min_x.max(keep.min_x),
        min_y: area.min_y.max(keep.min_y),
        max_x: area.max_x.min(keep.max_x),
        max_y: area.max_y.min(keep.max_y),
    };
    mesh.streets = mesh::street_lines(&streets, &relief, origin, &within);
    mesh.railways = mesh::rail_lines(&railways, &relief, origin, &within);
    if args.game {
        (mesh.collision_positions, mesh.collision_triangles) = mesh::collision(&relief, &within, origin);
    }
    mesh.waters = mesh::water_surfaces(&relief, origin, keep);
    mesh.latitude = place.latitude;
    mesh.longitude = place.longitude;
    mesh.history = old_photos;
    if !mesh.history.is_empty() {
        mesh.bare = Some(mesh::bare_ground(&relief, area, keep, origin));
    }
    mesh.photo_area = [
        (area.min_x - origin[0]) as f32,
        (area.min_y - origin[1]) as f32,
        (area.max_x - origin[0]) as f32,
        (area.max_y - origin[1]) as f32,
    ];
    mesh.solar_ideal = solar.ideal as f32;
    mesh.solar = solar
        .samples
        .iter()
        .filter(|sample| keep.contains(sample.position[0], sample.position[1]))
        .map(|sample| {
            let [x, y, z] = sample.position;
            [
                (x - origin[0]) as f32,
                (y - origin[1]) as f32,
                (z - origin[2]) as f32,
                sample.energy as f32,
                sample.slope[0] as f32,
                sample.slope[1] as f32,
            ]
        })
        .collect();
    for footprint in &mut mesh.footprints {
        footprint.sun = solar.buildings.get(footprint.building).copied().flatten();
        footprint.price = prices.get(footprint.building).copied().flatten();
        footprint.facts = records.get(footprint.building).cloned().flatten();
        if let Some(year) = buildings[footprint.building].built {
            let facts = footprint.facts.get_or_insert_with(Facts::default);
            facts.built = facts.built.or(Some(year));
        }
    }
    mesh.provenance = provenance(country);
    tally.buildings = mesh.footprints.len();
    tally.streets = mesh.streets.len();
    tally.railways = mesh.railways.len();
    tally.waters = mesh.waters.len();
    tally.trees = mesh.crowns.len();
    tally.lamps = mesh.lamp_heads.len();
    tally.priced = mesh.footprints.iter().filter(|footprint| footprint.price.is_some()).count();
    tally.dated = mesh
        .footprints
        .iter()
        .filter(|footprint| footprint.facts.as_ref().is_some_and(|facts| facts.built.is_some()))
        .count();
    tally.labeled = mesh
        .footprints
        .iter()
        .filter(|footprint| footprint.facts.as_ref().is_some_and(|facts| facts.energy.is_some()))
        .count();
    tally.sales = mesh
        .footprints
        .iter()
        .filter_map(|footprint| footprint.price.map(|price| price.sales))
        .sum();
    Ok(Part {
        mesh,
        photo,
        points: colored,
        relief,
        tally,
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
        progress::warn(&format!("{warning}: {error}"));
        Vec::new()
    })
}

fn read_points(
    country: &dyn Country,
    area: &Area,
    buildings: &[Building],
) -> Result<(Vec<LidarPoint>, bool)> {
    let points = country.lidar(area)?;
    if !points.is_empty() {
        return Ok((points, false));
    }
    progress::warn(
        "no LiDAR here yet: ground from the terrain model, buildings raised to their recorded height \
         with flat roofs, trees sown in the woods",
    );
    let terrain = country.terrain(area, STAND_IN_TERRAIN_CELL)?;
    let vegetation = or_nothing(country.vegetation(area), "no vegetation outlines");
    let points = stand_in::points(area, &terrain, buildings, &vegetation);
    if points.is_empty() {
        return Err("no point at all in this area".into());
    }
    Ok((points, true))
}

fn landscape(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    area: &Area,
    origin: [f64; 3],
) -> Option<Horizon> {
    let wide = Area::around(place.x, place.y, 2.0 * args.radius);
    let side = 4.0 * args.radius;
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
            progress::warn(&format!("no landscape around: {error}"));
            None
        }
    }
}

fn file_name(label: &str) -> String {
    let words = label
        .to_lowercase()
        .chars()
        .map(|character| match character {
            'à' | 'â' | 'ä' | 'á' | 'ą' => "a".to_string(),
            'ç' | 'ć' => "c".to_string(),
            'é' | 'è' | 'ê' | 'ë' | 'ę' => "e".to_string(),
            'î' | 'ï' | 'í' => "i".to_string(),
            'ô' | 'ö' | 'ó' => "o".to_string(),
            'ù' | 'û' | 'ü' | 'ú' => "u".to_string(),
            'ł' => "l".to_string(),
            'ń' => "n".to_string(),
            'ś' => "s".to_string(),
            'ź' | 'ż' => "z".to_string(),
            'ÿ' => "y".to_string(),
            'ß' => "ss".to_string(),
            'œ' => "oe".to_string(),
            'æ' => "ae".to_string(),
            other => other.to_string(),
        })
        .collect::<String>()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect::<Vec<_>>();
    let mut name = String::new();
    for word in words {
        if !name.is_empty() && name.len() + 1 + word.len() > LONGEST_FILE_NAME {
            break;
        }
        if !name.is_empty() {
            name.push('-');
        }
        name.push_str(&word);
    }
    name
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
            history: false,
            no_windows: false,
            game: false,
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
        let nodes: Vec<&str> = glb["scenes"][0]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| glb["nodes"][node.as_u64().unwrap() as usize]["name"].as_str().unwrap())
            .collect();
        assert_eq!(nodes, ["scene", "landscape"]);
        assert_eq!(glb["asset"]["copyright"], "Testland open data");
        let extras = &glb["scenes"][0]["extras"];
        assert_eq!(extras["streets"][0]["name"], testland::STREET);
        assert_eq!(extras["railways"][0]["nature"], "Tramway");
        assert_eq!(extras["water"].as_array().unwrap().len(), 1);
        assert_eq!(extras["latitude"], testland::LATITUDE);
        assert!(
            extras["buildings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|building| building["price"]["per_square_meter"] == testland::SOLD_AT)
        );
        assert!(
            extras["buildings"]
                .as_array()
                .unwrap()
                .iter()
                .any(|building| building["record"]["built"] == testland::BUILT_IN && building["record"]["energy"] == "D")
        );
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
        assert_eq!(overlays("streets"), 3);
        assert_eq!(overlays("railways"), 3);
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
        assert_eq!(file_name("Place du Molard 2 1204 Genève"), "place-du-molard-2-1204-geneve");
        assert_eq!(file_name("Zürich, Bahnhofstraße"), "zurich-bahnhofstrasse");
        assert_eq!(file_name("Rynek Główny 1, Kraków"), "rynek-glowny-1-krakow");
        let endless = file_name(&"Rothrist,Moosleerau,Winznau,".repeat(40));
        assert!(endless.len() <= LONGEST_FILE_NAME && endless.starts_with("rothrist-moosleerau") && !endless.ends_with('-'));
    }
}
