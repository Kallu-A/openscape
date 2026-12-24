mod naming;
mod part;
pub mod progress;
mod recap;

use crate::Args;
use crate::Result;
use crate::country::{Country, Place, Sale};
use crate::export::{glb, ply};
use crate::geo::area::Area;
use crate::lidar::colors::ColoredPoint;
use crate::mesh::{self, Mesh, Provenance};
use crate::photo;
use crate::relief::Relief;
use image::{RgbImage, imageops};
use naming::file_name;
use part::{landscape, make_part};
use progress::step;
use recap::report;
use serde_json::{Value, json};
use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::time::Instant;

type Points = ply::Writer<BufWriter<fs::File>>;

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

pub fn run(country: &dyn Country, args: &Args) -> Result<()> {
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
        "time_zone": provenance.time_zone,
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
        time_zone: country.time_zone().to_string(),
    }
}

fn or_nothing<T>(found: Result<Vec<T>>, warning: &str) -> Vec<T> {
    found.unwrap_or_else(|error| {
        progress::warn(&format!("{warning}: {error}"));
        Vec::new()
    })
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
}
