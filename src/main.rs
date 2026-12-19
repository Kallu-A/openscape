mod geoplateforme;
mod ply;
mod range_reader;
mod scene;

use clap::Parser;
use scene::Area;
use std::error::Error;
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about = "Turns a French address into a colored 3D scene from IGN open data")]
struct Args {
    /// Address or place, for example "place du capitole toulouse"
    address: String,
    /// Half the side of the square kept around the address, in meters
    #[arg(long, default_value_t = 100.0)]
    radius: f64,
    /// PLY file to write
    #[arg(short, long, default_value = "scene.ply")]
    output: PathBuf,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();

    let place = geoplateforme::locate(&args.address)?;
    println!("{} (Lambert-93 {:.0}, {:.0})", place.label, place.x, place.y);
    let area = Area::around(place.x, place.y, args.radius);

    let tiles = geoplateforme::lidar_tiles(&area)?;
    if tiles.is_empty() {
        return Err("LiDAR HD does not cover this place yet".into());
    }
    let mut points = Vec::new();
    for url in &tiles {
        println!("reading {url}");
        points.extend(scene::read_points(url, &area)?);
    }
    if points.is_empty() {
        return Err("no LiDAR point in this area".into());
    }
    println!("{} points", points.len());

    println!("downloading the aerial photo");
    let photo = geoplateforme::aerial_photo(&area)?;
    let scene = scene::colorize(&points, &photo, &area);

    ply::write(&args.output, &scene)?;
    println!("wrote {}", args.output.display());
    Ok(())
}
