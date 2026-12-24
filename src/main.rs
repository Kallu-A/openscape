mod buildings;
mod country;
mod export;
mod geo;
mod lidar;
mod mesh;
mod net;
mod photo;
mod relief;
mod run;

use clap::Parser;
use std::path::PathBuf;
use std::process::ExitCode;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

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

fn main() -> ExitCode {
    let args = Args::parse();
    net::cache::open(!args.no_cache);
    match country::named(&args.country).and_then(|country| run::run(country.as_ref(), &args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            run::progress::fail(&error.to_string());
            ExitCode::FAILURE
        }
    }
}
