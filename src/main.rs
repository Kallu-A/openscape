mod building;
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
mod roofs;
mod scene;
mod stand_in;
mod trees;

use building::Building;
use clap::Parser;
use country::{Country, Place};
use image::RgbImage;
use mesh::{Mesh, Provenance};
use relief::Relief;
use scene::{Area, ColoredPoint, LidarPoint};
use std::fs;
use std::path::{Path, PathBuf};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

const PHOTO_RESOLUTION: f64 = 0.2;
const STAND_IN_TERRAIN_CELL: f64 = 1.0;
const TILE_SIZE: f32 = 200.0;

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
    /// Write 200 m tiles and a scene.json the viewer loads progressively, instead of one GLB
    #[arg(long)]
    tiles: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let country = country::named(&args.country)?;
    let country = country.as_ref();

    let place = country.locate(&args.address)?;
    println!(
        "{} ({} {:.0}, {:.0})",
        place.label,
        country.coordinates(),
        place.x,
        place.y
    );
    let area = Area::around(place.x, place.y, args.radius);

    let buildings = or_nothing(
        country.buildings(&area),
        "no building outlines, one facade color for all",
    );
    println!("{} building outlines", buildings.len());
    let points = read_points(country, &area, &buildings)?;
    report_points(&points);

    println!("downloading the aerial photo");
    let photo = photo::lift_shadows(&country.aerial_photo(&area, PHOTO_RESOLUTION)?);
    let water = or_nothing(country.water(&area), "no water outlines");
    println!("{} water surfaces", water.len());
    let mut relief = Relief::measure(&points, &photo, &buildings, &area);
    relief.lay_water(&water);
    report_relief(&relief);

    let scene = scene::colorize(&points, &photo, &area, &relief);
    let mut mesh = mesh::build(&relief, &photo, &buildings, &area);
    mesh.provenance = Provenance {
        country: country.code().to_string(),
        coordinates: country.coordinates().to_string(),
        credit: country.credit().to_string(),
    };
    if !args.no_horizon {
        add_landscape(country, &mut mesh, &place, &area, args.radius, args.winter);
    }
    if args.night {
        mesh.turn_to_night();
    }
    let photo = if args.winter {
        mesh.turn_to_winter();
        photo::snow(&photo)
    } else {
        photo
    };
    write_outputs(&args, &place, &scene, mesh, &photo)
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

fn add_landscape(
    country: &dyn Country,
    mesh: &mut Mesh,
    place: &Place,
    area: &Area,
    radius: f64,
    winter: bool,
) {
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
            let photo = if winter { photo::snow(&photo) } else { photo };
            mesh.horizon = Some(mesh::horizon(&wide, &terrain, photo, area, mesh.origin));
        }
        Err(error) => println!("no landscape around: {error}"),
    }
}

fn write_outputs(
    args: &Args,
    place: &Place,
    scene: &[ColoredPoint],
    mesh: Mesh,
    photo: &RgbImage,
) -> Result<()> {
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from("res").join(format!("{}.ply", file_name(&place.label))));
    if let Some(folder) = output.parent() {
        fs::create_dir_all(folder)?;
    }
    ply::write(&output, scene, &mesh.provenance.credit)?;

    let stem = output.file_stem().unwrap_or_default().to_string_lossy();
    let night = if args.night { "-night" } else { "" };
    let winter = if args.winter { "-winter" } else { "" };
    if args.tiles {
        let folder = output.with_file_name(format!("{stem}{night}{winter}.tiles"));
        let count = write_tiles(&folder, mesh, photo)?;
        println!(
            "wrote {} (points) and {count} tiles in {}",
            output.display(),
            folder.display()
        );
    } else {
        let glb_output = output.with_file_name(format!("{stem}{night}{winter}.glb"));
        glb::write(&glb_output, &mesh, photo)?;
        println!(
            "wrote {} (points) and {} (mesh)",
            output.display(),
            glb_output.display()
        );
    }
    Ok(())
}

fn write_tiles(folder: &Path, mut mesh: Mesh, photo: &RgbImage) -> Result<usize> {
    fs::create_dir_all(folder)?;
    let mut listed = Vec::new();
    for ([column, row], tile) in mesh.split(TILE_SIZE) {
        let file = format!("tile_{column}_{row}.glb");
        glb::write(&folder.join(&file), &tile, photo)?;
        let center = [
            (column as f32 + 0.5) * TILE_SIZE,
            (row as f32 + 0.5) * TILE_SIZE,
        ];
        listed.push(serde_json::json!({ "file": file, "center": center, "size": TILE_SIZE }));
    }
    let horizon = match mesh.horizon.take() {
        Some(horizon) => {
            let landscape = Mesh {
                horizon: Some(horizon),
                origin: mesh.origin,
                provenance: mesh.provenance.clone(),
                night: mesh.night,
                winter: mesh.winter,
                ..Mesh::default()
            };
            glb::write(&folder.join("horizon.glb"), &landscape, photo)?;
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
        "country": mesh.provenance.country,
        "coordinates": mesh.provenance.coordinates,
        "origin": [mesh.origin[0], mesh.origin[1]],
        "lowest": mesh.origin[2],
    });
    fs::write(
        folder.join("scene.json"),
        serde_json::to_string_pretty(&manifest)?,
    )?;
    Ok(count)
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
        assert_eq!(
            file_name("Place du Capitole 31000 Toulouse"),
            "place-du-capitole-31000-toulouse"
        );
    }
}
