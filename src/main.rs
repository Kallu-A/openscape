mod facades;
mod geoplateforme;
mod glb;
mod grid;
mod mesh;
mod outlines;
mod ply;
mod range_reader;
mod relief;
mod roofs;
mod scene;
mod stand_in;
mod trees;

use clap::Parser;
use rayon::prelude::*;
use relief::Relief;
use scene::{Area, LidarPoint};
use std::error::Error;
use std::fs;
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Turns a French address into a colored 3D scene from IGN open data")]
struct Args {
    /// Address or place, for example "place du capitole toulouse"
    address: String,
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
    /// Write 200 m tiles and a scene.json the viewer loads progressively, instead of one GLB
    #[arg(long)]
    tiles: bool,
}

const TILE_SIZE: f32 = 200.0;

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();

    let place = geoplateforme::locate(&args.address)?;
    println!("{} (Lambert-93 {:.0}, {:.0})", place.label, place.x, place.y);
    let area = Area::around(place.x, place.y, args.radius);

    let buildings = geoplateforme::buildings(&area).unwrap_or_else(|error| {
        println!("no building outlines, one facade color for all: {error}");
        Vec::new()
    });
    println!("{} building outlines", buildings.len());

    let tiles = geoplateforme::lidar_tiles(&area)?;
    let points = if tiles.is_empty() {
        println!(
            "LiDAR HD does not cover this place yet: ground from the RGE ALTI terrain model, \
             buildings raised to their BD TOPO height with flat roofs, trees sown in the BD TOPO woods"
        );
        let terrain = geoplateforme::terrain(&area, 1.0)?;
        let vegetation = geoplateforme::vegetation(&area).unwrap_or_else(|error| {
            println!("no vegetation outlines: {error}");
            Vec::new()
        });
        stand_in::points(&area, &terrain, &buildings, &vegetation)
    } else {
        for url in &tiles {
            println!("reading {url}");
        }
        let read: Vec<Result<Vec<LidarPoint>, String>> = tiles
            .par_iter()
            .map(|url| scene::read_points(url, &area).map_err(|error| format!("{url}: {error}")))
            .collect();
        let mut points = Vec::new();
        for tile in read {
            points.extend(tile?);
        }
        points
    };
    if points.is_empty() {
        return Err("no LiDAR point in this area".into());
    }
    let share = |classes: &[u8]| {
        points.iter().filter(|point| classes.contains(&point.class)).count() * 100 / points.len()
    };
    println!(
        "{} points: ground {}%, buildings {}%, vegetation {}%",
        points.len(),
        share(&[2]),
        share(&[6]),
        share(&[3, 4, 5])
    );

    println!("downloading the aerial photo");
    let photo = scene::lift_shadows(&geoplateforme::aerial_photo(&area, 0.2)?);
    let water = geoplateforme::water(&area).unwrap_or_else(|error| {
        println!("no water outlines: {error}");
        Vec::new()
    });
    println!("{} water surfaces", water.len());
    let mut relief = Relief::measure(&points, &photo, &buildings, &area);
    relief.lay_water(&water);
    println!(
        "roofs lean {:.2} m east and {:.2} m north per meter of height on the photo",
        relief.lean[0], relief.lean[1]
    );
    let [red, green, blue] = relief.facade;
    let colored = relief.building_facades.iter().filter(|facade| facade.is_some()).count();
    println!(
        "facade color, median of the walls the photo shows: rgb({red:.0}, {green:.0}, {blue:.0}), \
         {colored} buildings with their own"
    );
    let scene = scene::colorize(&points, &photo, &area, &relief);
    let mut mesh = mesh::build(&relief, &photo, &buildings, &area);
    println!("{} lamp posts, {} chimney stacks", relief.lamps.len(), relief.chimneys.len());
    if !args.no_horizon {
        println!("downloading the landscape {:.0} m around", args.radius);
        let wide = Area::around(place.x, place.y, 2.0 * args.radius);
        let side = 4.0 * args.radius;
        let terrain_cell = (side / 160.0).clamp(1.0, 25.0);
        let photo_resolution = (side / 2000.0).clamp(1.0, 5.0);
        let landscape = geoplateforme::terrain(&wide, terrain_cell).and_then(|terrain| {
            Ok((terrain, scene::lift_shadows(&geoplateforme::aerial_photo(&wide, photo_resolution)?)))
        });
        match landscape {
            Ok((terrain, wide_photo)) => {
                let wide_photo = if args.winter { scene::snow(&wide_photo) } else { wide_photo };
                mesh.horizon = Some(mesh::horizon(&wide, &terrain, wide_photo, &area, mesh.origin));
            }
            Err(error) => println!("no landscape around: {error}"),
        }
    }
    if args.night {
        mesh.turn_to_night();
    }
    let photo = if args.winter {
        mesh.turn_to_winter();
        scene::snow(&photo)
    } else {
        photo
    };

    let output = args
        .output
        .unwrap_or_else(|| PathBuf::from("res").join(format!("{}.ply", file_name(&place.label))));
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }
    ply::write(&output, &scene)?;
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let night = if args.night { "-night" } else { "" };
    let winter = if args.winter { "-winter" } else { "" };
    if args.tiles {
        let folder = output.with_file_name(format!("{stem}{night}{winter}.tiles"));
        fs::create_dir_all(&folder)?;
        let mut listed = Vec::new();
        for ([column, row], tile) in mesh.split(TILE_SIZE) {
            let file = format!("tile_{column}_{row}.glb");
            glb::write(&folder.join(&file), &tile, &photo)?;
            let center = [(column as f32 + 0.5) * TILE_SIZE, (row as f32 + 0.5) * TILE_SIZE];
            listed.push(serde_json::json!({ "file": file, "center": center, "size": TILE_SIZE }));
        }
        let horizon = match mesh.horizon.take() {
            Some(horizon) => {
                let landscape = mesh::Mesh { horizon: Some(horizon), origin: mesh.origin, night: mesh.night, winter: mesh.winter, ..Default::default() };
                glb::write(&folder.join("horizon.glb"), &landscape, &photo)?;
                serde_json::json!("horizon.glb")
            }
            None => serde_json::Value::Null,
        };
        let count = listed.len();
        let manifest = serde_json::json!({
            "tiles": listed,
            "horizon": horizon,
            "night": mesh.night,
            "winter": mesh.winter,
            "origin": [mesh.origin[0], mesh.origin[1]],
            "lowest": mesh.origin[2],
        });
        fs::write(folder.join("scene.json"), serde_json::to_string_pretty(&manifest)?)?;
        println!("wrote {} (points) and {count} tiles in {}", output.display(), folder.display());
    } else {
        let glb_output = output.with_file_name(format!("{stem}{night}{winter}.glb"));
        glb::write(&glb_output, &mesh, &photo)?;
        println!("wrote {} (points) and {} (mesh)", output.display(), glb_output.display());
    }
    Ok(())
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

    #[test]
    fn the_result_file_is_named_after_the_address() {
        assert_eq!(file_name("Place du Capitole 31000 Toulouse"), "place-du-capitole-31000-toulouse");
    }
}
