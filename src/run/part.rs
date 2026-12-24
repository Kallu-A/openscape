use super::progress::{self, step};
use super::{Part, Tally, or_nothing, provenance};
use super::{SHARE_BUILDINGS, SHARE_LIDAR, SHARE_MESH, SHARE_OLD_PHOTOS, SHARE_OVERLAYS, SHARE_PHOTO, SHARE_RECORDS, SHARE_RELIEF, SHARE_SOLAR};
use crate::Args;
use crate::Result;
use crate::buildings::{Building, prices, records};
use crate::country::{Country, Facts, Place, Sale};
use crate::geo::area::Area;
use crate::lidar::colors::{self, ColoredPoint};
use crate::lidar::{LidarPoint, stand_in};
use crate::mesh::{self, Horizon};
use crate::photo;
use crate::relief::{Relief, solar};

const PHOTO_RESOLUTION: f64 = 0.2;
const OLD_PHOTO_RESOLUTION: f64 = 0.5;
const STAND_IN_TERRAIN_CELL: f64 = 1.0;

pub fn make_part(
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
        let colored: Vec<ColoredPoint> = colors::colorize(&points, &photo, area, &relief, origin)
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

pub fn landscape(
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
