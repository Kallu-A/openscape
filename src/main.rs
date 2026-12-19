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
    /// Night scene for the GLB: dark streets and roofs, some windows lit
    #[arg(long)]
    night: bool,
}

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
        let terrain = geoplateforme::terrain(&area)?;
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
    let photo = scene::lift_shadows(&geoplateforme::aerial_photo(&area)?);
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
    if args.night {
        mesh.turn_to_night();
    }

    let output = args
        .output
        .unwrap_or_else(|| PathBuf::from("res").join(format!("{}.ply", file_name(&place.label))));
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }
    ply::write(&output, &scene)?;
    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let night = if args.night { "-night" } else { "" };
    let glb_output = output.with_file_name(format!("{stem}{night}.glb"));
    glb::write(&glb_output, &mesh, &photo)?;
    println!("wrote {} (points) and {} (mesh)", output.display(), glb_output.display());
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
