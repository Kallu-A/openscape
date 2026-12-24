mod ground;
mod horizon;
mod props;
mod roof_edges;
mod overlays;
mod roof_covers;
mod rough;
mod seasons;
mod solids;
mod walls;

pub use horizon::horizon;
pub use rough::{collision, rough};
pub use overlays::{rail_lines, street_lines, water_surfaces};
pub use walls::without_openings;

use crate::buildings::Building;
use crate::buildings::facades::{Look, Style};
use crate::buildings::outlines::Outlines;
use crate::buildings::prices::Price;
use crate::country::Facts;
use crate::geo::area::Area;
use crate::geo::geometry::bounds;
use crate::photo::photo_color;
use crate::relief::roofing::{self, Roofing};
use crate::relief::solar::RoofSun;
use crate::relief::trees;
use crate::relief::{Relief, median};
use image::RgbImage;
use rayon::prelude::*;
use walls::Walls;

#[derive(Default)]
pub struct Mesh {
    pub ground_positions: Vec<[f32; 3]>,
    pub ground_uvs: Vec<[f32; 2]>,
    pub ground_colors: Vec<[f32; 3]>,
    pub ground_triangles: Vec<[u32; 3]>,
    pub painted_positions: Vec<[f32; 3]>,
    pub painted_colors: Vec<[f32; 3]>,
    pub painted_triangles: Vec<[u32; 3]>,
    pub facades: Vec<FacadeSurface>,
    pub roofs: Vec<roof_covers::RoofSurface>,
    pub footprints: Vec<Footprint>,
    pub lamps: Vec<[f32; 3]>,
    pub lamp_heads: Vec<u32>,
    pub crowns: Vec<Crown>,
    pub streets: Vec<overlays::StreetLine>,
    pub railways: Vec<overlays::RailLine>,
    pub waters: Vec<overlays::WaterSurface>,
    pub solar: Vec<[f32; 6]>,
    pub history: Vec<(String, RgbImage)>,
    pub photo_area: [f32; 4],
    pub solar_ideal: f32,
    pub bare: Option<Bare>,
    pub collision_positions: Vec<[f32; 3]>,
    pub collision_triangles: Vec<[u32; 3]>,
    pub horizon: Option<Horizon>,
    pub origin: [f64; 3],
    pub latitude: f64,
    pub longitude: f64,
    pub provenance: Provenance,
    pub night: bool,
    pub winter: bool,
}

#[derive(Clone, Default)]
pub struct Provenance {
    pub country: String,
    pub coordinates: String,
    pub credit: String,
    pub time_zone: String,
}

#[derive(Clone)]
pub struct Footprint {
    pub ring: Vec<[f32; 2]>,
    pub base: f32,
    pub top: f32,
    pub nature: String,
    pub usage: String,
    pub floors: Option<f64>,
    pub height: Option<f64>,
    pub roof: Option<Roofing>,
    pub building: usize,
    pub sun: Option<RoofSun>,
    pub price: Option<Price>,
    pub facts: Option<Facts>,
}

pub struct Crown {
    pub first: u32,
    pub end: u32,
    pub conifer: bool,
}

pub struct Horizon {
    pub photo: RgbImage,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

pub struct FacadeSurface {
    pub look: Look,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

const LAMP_REACH: f32 = 9.0;
const BARE_STEP: f64 = 2.0;
const STEEP_ROOF_RISE: f64 = 0.6;
const LAMP_HEAD_VERTICES: u32 = 24;

pub struct Bare {
    pub west: f32,
    pub east: f32,
    pub south: f32,
    pub north: f32,
    pub columns: usize,
    pub heights: Vec<i32>,
}

pub fn bare_ground(relief: &Relief, area: &Area, keep: &Area, origin: [f64; 3]) -> Bare {
    let west = area.min_x.max(keep.min_x);
    let east = area.max_x.min(keep.max_x);
    let south = area.min_y.max(keep.min_y);
    let north = area.max_y.min(keep.max_y);
    let columns = ((east - west) / BARE_STEP).ceil().max(1.0) as usize + 1;
    let rows = ((north - south) / BARE_STEP).ceil().max(1.0) as usize + 1;
    let heights = (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (row, column)))
        .map(|(row, column)| {
            let x = west + (east - west) * column as f64 / (columns - 1) as f64;
            let y = north - (north - south) * row as f64 / (rows - 1) as f64;
            let ground = relief.ground.smooth_at(x, y);
            let height = if ground.is_nan() { relief.lowest } else { ground };
            ((height - origin[2]) * 100.0).round() as i32
        })
        .collect();
    Bare {
        west: (west - origin[0]) as f32,
        east: (east - origin[0]) as f32,
        south: (south - origin[1]) as f32,
        north: (north - origin[1]) as f32,
        columns,
        heights,
    }
}

pub fn build(
    relief: &Relief,
    photo: &RgbImage,
    buildings: &[Building],
    area: &Area,
    origin: [f64; 3],
    keep: &Area,
    roof_textures: bool,
) -> Mesh {
    let surface = &relief.surface;
    let columns = surface.columns();
    let standing = solids::standing(relief, buildings);
    let under_solid = |x: f64, y: f64| {
        let building = relief.buildings.at(x, y);
        !building.is_nan() && standing[building as usize]
    };
    let overhangs = solids::overhangs(relief, &standing);
    let corners: Vec<[f64; 3]> = surface
        .cell_centers()
        .enumerate()
        .map(|(index, (x, y))| {
            let z = if under_solid(x, y) || overhangs[index] { relief.ground.smooth_at(x, y) } else { surface.at(x, y) };
            [x, y, z]
        })
        .collect();
    let kept_cells = |low: f64, high: f64, first: f64, count: usize| {
        let inside =
            |cell: usize| (low..high).contains(&(first + (cell as f64 + 0.5) * surface.cell_size()));
        let start = (0..count).find(|&cell| inside(cell)).unwrap_or(count);
        let end = (start..count).find(|&cell| !inside(cell)).unwrap_or(count);
        start..end
    };
    let cell_columns = kept_cells(keep.min_x, keep.max_x, corners[0][0], columns - 1);
    let cell_rows = kept_cells(keep.min_y, keep.max_y, corners[0][1], surface.rows() - 1);

    let mut outlines = Outlines::new(buildings);
    outlines.add_roof_edges(roof_edges::traced(relief));
    let styles: Vec<Style> = buildings
        .iter()
        .map(|building| Style::of(Some(building)))
        .collect();
    let bases: Vec<f64> = buildings
        .iter()
        .map(|building| {
            building
                .rings
                .iter()
                .flatten()
                .map(|&[x, y]| relief.ground.at(x, y))
                .filter(|height| !height.is_nan())
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    let placed: Vec<[f64; 3]> = corners
        .iter()
        .map(|&[x, y, z]| {
            let [x, y] = outlines.snap([x, y]);
            [x, y, z]
        })
        .collect();

    let ground_positions = placed.iter().map(|&corner| local(corner, origin)).collect();
    let ground_uvs = placed
        .iter()
        .map(|&corner| {
            let [x, y] = relief.on_photo(corner);
            [
                ((x - area.min_x) / (area.max_x - area.min_x)) as f32,
                ((area.max_y - y) / (area.max_y - area.min_y)) as f32,
            ]
        })
        .collect();

    let ground_colors = corners
        .par_iter()
        .map(|&[x, y, z]| {
            let light = ground::openness(surface, x, y, z);
            let tint = if relief.water.at(x, y).is_nan() {
                [1.0, 1.0, 1.0]
            } else {
                [0.9, 0.96, 1.0]
            };
            tint.map(|channel| (channel * light) as f32)
        })
        .collect();

    let roofings = roofing::measure(relief, photo, area, buildings.len());
    let mut tops = vec![f64::NEG_INFINITY; buildings.len()];
    for (x, y) in relief.buildings.cell_centers() {
        let building = relief.buildings.at(x, y);
        if !building.is_nan() {
            tops[building as usize] = tops[building as usize].max(surface.at(x, y));
        }
    }

    let mut mesh = Mesh {
        ground_positions,
        ground_uvs,
        ground_colors,
        footprints: buildings
            .iter()
            .enumerate()
            .filter(|(_, building)| {
                let (low, high) = bounds(&building.rings);
                keep.contains((low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0)
            })
            .map(|(index, building)| {
                let base = if bases[index].is_finite() {
                    bases[index]
                } else {
                    relief.lowest
                };
                let top = if tops[index].is_finite() {
                    tops[index]
                } else {
                    base + building.height.unwrap_or(6.0)
                };
                Footprint {
                    ring: building.rings.first().map_or_else(Vec::new, |ring| {
                        ring.iter()
                            .map(|&[x, y]| [(x - origin[0]) as f32, (y - origin[1]) as f32])
                            .collect()
                    }),
                    base: (base - origin[2]) as f32,
                    top: (top - origin[2]) as f32,
                    nature: building.nature.clone(),
                    usage: building.usage.clone(),
                    floors: building.floors,
                    height: building.height,
                    roof: roofings[index].map(|(roofing, _)| roofing),
                    building: index,
                    sun: None,
                    price: None,
                    facts: None,
                }
            })
            .collect(),
        lamps: relief
            .lamps
            .iter()
            .map(|lamp| local([lamp.x, lamp.y, lamp.ground], origin))
            .collect(),
        origin,
        ..Mesh::default()
    };
    let walls = Walls {
        relief,
        outlines: &outlines,
        styles: &styles,
        bases: &bases,
        corners: &corners,
        placed: &placed,
        origin,
    };
    let mut ground_cells = vec![false; (columns - 1) * (surface.rows() - 1)];
    for row in cell_rows.clone() {
        for column in cell_columns.clone() {
            let quad = [
                row * columns + column,
                row * columns + column + 1,
                (row + 1) * columns + column + 1,
                (row + 1) * columns + column,
            ];
            if quad.iter().all(|&index| under_solid(corners[index][0], corners[index][1])) {
                continue;
            }
            if walls.add(&mut mesh, quad) {
                continue;
            }
            let half = surface.cell_size() / 2.0;
            let [x, y, _] = corners[quad[0]];
            let building = relief.buildings.at(x + half, y + half);
            let heights = quad.map(|index| placed[index][2]);
            let rise = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                - heights.iter().copied().fold(f64::INFINITY, f64::min);
            let covering = ((roof_textures || rise > STEEP_ROOF_RISE) && !building.is_nan() && !standing[building as usize])
                .then(|| roofings.get(building as usize).copied().flatten())
                .flatten();
            match covering {
                Some((roofing, tint)) => {
                    let shades = quad.map(|index| mesh.ground_colors[index]);
                    roof_covers::add_roof_cell(
                        &mut mesh,
                        roofing,
                        tint,
                        quad.map(|index| placed[index]),
                        shades,
                        surface.cell_size(),
                        origin,
                    );
                }
                None => ground_cells[row * (columns - 1) + column] = true,
            }
        }
    }

    let near_lamp = ground::cells_near_lamps(
        &relief.lamps,
        corners[0],
        surface.cell_size(),
        columns,
        surface.rows(),
    );
    let border = ground::plinth_border(columns, cell_columns.clone(), cell_rows.clone());
    let lowered = walls.add_cut_faces(&mut mesh, &border);
    ground::add_plinth(&mut mesh, columns, cell_columns, cell_rows, |index| lowered.get(&index).copied());
    ground::merge_flat_ground(
        &mut mesh,
        columns,
        surface.rows(),
        &ground_cells,
        &near_lamp,
    );
    ground::drop_unused_ground_vertices(&mut mesh);

    let solids = solids::Solids {
        relief,
        buildings,
        styles: &styles,
        bases: &bases,
        roofings: &roofings,
        area,
        origin,
        roof_textures,
    };
    for (index, building) in buildings.iter().enumerate() {
        let (low, high) = bounds(&building.rings);
        if standing[index] && keep.contains((low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0) {
            let base = if bases[index].is_finite() { bases[index] } else { relief.lowest };
            let fallback = if tops[index].is_finite() { tops[index] } else { base + building.height.unwrap_or(6.0) };
            solids.add(&mut mesh, index, fallback);
        }
    }

    for chimney in &relief.chimneys {
        if keep.contains(chimney.low[0], chimney.low[1]) {
            let middle = [
                (chimney.low[0] + chimney.high[0]) / 2.0,
                (chimney.low[1] + chimney.high[1]) / 2.0,
            ];
            let masonry = relief.facade_at(middle[0], middle[1]);
            props::add_chimney(&mut mesh, chimney, masonry, origin);
        }
    }
    for lamp in &relief.lamps {
        if keep.contains(lamp.x, lamp.y) {
            props::add_lamp(&mut mesh, lamp, origin);
        }
    }

    for tree in trees::find(relief) {
        if !keep.contains(tree.x, tree.y) {
            continue;
        }
        let [photo_x, photo_y] = relief.on_photo([tree.x, tree.y, tree.ground + tree.height]);
        let reach = tree.crown_radius / 2.0;
        let samples: Vec<[u8; 3]> = (-4..=4)
            .flat_map(|i| (-4..=4).map(move |j| (i as f64 * reach / 4.0, j as f64 * reach / 4.0)))
            .map(|(dx, dy)| photo_color(photo, area, photo_x + dx, photo_y + dy))
            .collect();
        props::add_tree(&mut mesh, &tree, props::leafy(median(&samples)), origin);
    }
    mesh
}

fn local([x, y, z]: [f64; 3], origin: [f64; 3]) -> [f32; 3] {
    [
        (x - origin[0]) as f32,
        (y - origin[1]) as f32,
        (z - origin[2]) as f32,
    ]
}

fn paint(mesh: &mut Mesh, position: [f32; 3], color: [f64; 3]) {
    mesh.painted_positions.push(position);
    mesh.painted_colors
        .push(color.map(|channel| (channel / 255.0).clamp(0.0, 1.0) as f32));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buildings::Kind;
    use crate::buildings::facades::Openings;
    use crate::lidar::LidarPoint;
    use image::Rgb;

    #[test]
    fn the_bare_ground_follows_the_terrain_under_the_buildings_over_the_kept_square() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let buildings = [Building {
            rings: outline,
            ..Building::default()
        }];
        let relief = Relief::measure(&points, &photo, &buildings, &area);
        let keep = Area {
            min_x: -10.0,
            min_y: f64::NEG_INFINITY,
            max_x: f64::INFINITY,
            max_y: f64::INFINITY,
        };

        let bare = bare_ground(&relief, &area, &keep, [0.0, 0.0, relief.lowest]);

        assert_eq!((bare.west, bare.east, bare.south, bare.north), (-10.0, 20.0, -20.0, 20.0));
        assert_eq!(bare.heights.len(), bare.columns * 21);
        assert!(bare.heights.iter().all(|&height| height.abs() < 50));
    }

    fn walls(mesh: &Mesh) -> Vec<[f32; 3]> {
        mesh.facades
            .iter()
            .flat_map(|facade| facade.positions.iter().copied())
            .collect()
    }

    #[test]
    fn a_building_edge_becomes_a_facade_wall_and_darkens_the_street_at_its_foot() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([255, 0, 0]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x < 0.0 { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }

        let relief = Relief::measure(&points, &photo, &[], &area);
        let mesh = build(
            &relief,
            &photo,
            &[],
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        assert!(!walls(&mesh).is_empty());
        assert!(walls(&mesh).iter().all(|position| position[0].abs() < 1.0));
        let light_at = |x: f32| {
            let distance = |position: &[f32; 3]| (position[0] - x).hypot(position[1] - 0.25);
            mesh.ground_positions
                .iter()
                .zip(&mesh.ground_colors)
                .filter(|(position, _)| position[2].abs() < 0.01)
                .min_by(|a, b| distance(a.0).total_cmp(&distance(b.0)))
                .map(|(_, color)| color[0])
                .unwrap()
        };
        assert!(light_at(0.75) < light_at(8.75) - 0.1);
    }

    fn stepped_block(high_side: f64) -> Mesh {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![
            [-6.0, -6.0],
            [6.0, -6.0],
            [6.0, 6.0],
            [-6.0, 6.0],
            [-6.0, -6.0],
        ]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let inside = x.abs() < 6.0 && y.abs() < 6.0;
                let (z, class) = match (inside, x < 0.0) {
                    (true, true) => (high_side, 6),
                    (true, false) => (9.0, 6),
                    _ => (0.0, 2),
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let flats = Building {
            rings: outline,
            kind: Kind::Home,
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        };
        let buildings = [flats];

        let relief = Relief::measure(&points, &photo, &buildings, &area);
        build(
            &relief,
            &photo,
            &buildings,
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        )
    }

    fn facade_heights(mesh: &Mesh, openings: Openings) -> Vec<f32> {
        mesh.facades
            .iter()
            .filter(|facade| facade.look.openings == openings)
            .flat_map(|facade| facade.positions.iter().map(|position| position[2]))
            .collect()
    }

    #[test]
    fn a_low_step_inside_the_roof_is_a_blind_wall_of_the_building_while_the_street_facades_get_a_door_and_windows() {
        let mesh = stepped_block(13.0);

        assert!(facade_heights(&mesh, Openings::Zinc).is_empty());
        let step: Vec<&[f32; 3]> = mesh
            .facades
            .iter()
            .filter(|facade| facade.look.openings == Openings::Blind)
            .flat_map(|facade| &facade.positions)
            .filter(|position| position[0].abs() < 0.5 && position[1].abs() < 5.0)
            .collect();
        assert!(!step.is_empty() && step.iter().all(|position| position[2] > 8.9));
        assert!(facade_heights(&mesh, Openings::Entrance).iter().any(|&z| z < 1.0));
        assert!(facade_heights(&mesh, Openings::Windows).iter().all(|&z| z > 2.99));
    }

    #[test]
    fn an_eave_falling_in_two_short_steps_next_to_its_outline_becomes_a_wall_instead_of_a_stretched_photo() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 {
                    (2.4, 6)
                } else if (6.0..6.5).contains(&x) && y.abs() < 6.0 {
                    (1.2, 1)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let shed = Building {
            rings: vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]],
            kind: Kind::Home,
            ..Building::default()
        };
        let buildings = [shed];

        let relief = Relief::measure(&points, &photo, &buildings, &area);
        let mesh = build(
            &relief,
            &photo,
            &buildings,
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        assert!(
            mesh.facades
                .iter()
                .flat_map(|facade| &facade.positions)
                .any(|position| position[0] > 5.5 && position[1].abs() < 4.0)
        );
    }

    #[test]
    fn a_diagonal_roof_edge_without_a_recorded_outline_stands_as_one_straight_wall_instead_of_steps() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x + y < 0.0 { (8.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));

        let relief = Relief::measure(&points, &photo, &[], &area);
        let mesh = build(
            &relief,
            &photo,
            &[],
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        let across: Vec<f32> = mesh
            .facades
            .iter()
            .flat_map(|facade| &facade.positions)
            .map(|position| position[0] + position[1])
            .collect();
        assert!(!across.is_empty());
        let spread = across.iter().copied().fold(f32::NEG_INFINITY, f32::max)
            - across.iter().copied().fold(f32::INFINITY, f32::min);
        assert!(spread < 0.1, "the wall wanders {spread} m off a straight line");
    }

    #[test]
    fn a_building_straddling_two_tiles_is_built_whole_by_the_tile_holding_its_middle() {
        let west = build_kept(Area {
            max_x: 0.0,
            ..Area::EVERYWHERE
        });
        let east = build_kept(Area {
            min_x: 0.0,
            ..Area::EVERYWHERE
        });

        let walls_west_of_the_border = |mesh: &Mesh| {
            mesh.facades
                .iter()
                .flat_map(|facade| &facade.positions)
                .filter(|position| position[0] < -5.9 && position[2] > 5.0)
                .count()
        };
        assert_eq!(walls_west_of_the_border(&west), 0);
        assert!(walls_west_of_the_border(&east) > 0);
    }

    fn build_kept(keep: Area) -> Mesh {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 { (9.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let buildings = [Building {
            rings: vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]],
            kind: Kind::Home,
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        }];
        let relief = Relief::measure(&points, &photo, &buildings, &area);
        build(&relief, &photo, &buildings, &area, [0.0, 0.0, relief.lowest], &keep, false)
    }

    #[test]
    fn bare_walls_keep_every_wall_but_lose_their_windows_doors_and_dormers() {
        let mut mesh = stepped_block(15.0);
        let triangles: usize = mesh.facades.iter().map(|facade| facade.triangles.len()).sum();
        assert!(mesh.facades.iter().any(|facade| facade.look.openings == Openings::Windows));

        without_openings(&mut mesh);

        assert_eq!(mesh.facades.iter().map(|facade| facade.triangles.len()).sum::<usize>(), triangles);
        assert!(mesh.facades.iter().all(|facade| matches!(facade.look.openings, Openings::Blind | Openings::Zinc)));
        let looks: Vec<_> = mesh.facades.iter().map(|facade| facade.look).collect();
        assert!(looks.iter().enumerate().all(|(index, look)| !looks[..index].contains(look)));
    }

    #[test]
    fn a_part_rising_floors_above_the_rest_of_its_outline_gets_windows_instead_of_zinc() {
        let mesh = stepped_block(15.0);

        let zinc: Vec<&[f32; 3]> = mesh.facades.iter().filter(|facade| facade.look.openings == Openings::Zinc).flat_map(|facade| &facade.positions).collect();
        assert!(zinc.is_empty(), "zinc at {zinc:?}");
        assert!(facade_heights(&mesh, Openings::Windows).iter().any(|&z| z > 12.0));
    }

    #[test]
    fn walls_stand_straight_on_the_building_outline_instead_of_in_steps() {
        let area = Area::around(0.0, 0.0, 20.0);
        let (sin, cos) = 0.5_f64.sin_cos();
        let turn = |x: f64, y: f64| [x * cos - y * sin, x * sin + y * cos];
        let outline = vec![vec![
            turn(-6.0, -6.0),
            turn(6.0, -6.0),
            turn(6.0, 6.0),
            turn(-6.0, 6.0),
            turn(-6.0, -6.0),
        ]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let [along, across] = [x * cos + y * sin, -x * sin + y * cos];
                let inside = along.abs() < 6.0 && across.abs() < 6.0;
                let (z, class) = if inside { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let buildings = [Building {
            rings: outline,
            ..Building::default()
        }];

        let relief = Relief::measure(&points, &photo, &buildings, &area);
        let mesh = build(
            &relief,
            &photo,
            &buildings,
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        assert!(!walls(&mesh).is_empty());
        let off_the_outline: Vec<[f64; 2]> = walls(&mesh)
            .iter()
            .map(|position| {
                [
                    position[0] as f64 * cos + position[1] as f64 * sin,
                    -(position[0] as f64) * sin + position[1] as f64 * cos,
                ]
            })
            .filter(|[along, across]| (along.abs() - 6.0).hypot(across.abs() - 6.0) > 0.75)
            .filter(|[along, across]| {
                (along.abs() - 6.0).abs() >= 0.01 && (across.abs() - 6.0).abs() >= 0.01
            })
            .collect();
        assert!(
            off_the_outline.is_empty(),
            "wall corners off the outline: {off_the_outline:?}"
        );
    }

    fn scene_of(height: impl Fn(f64, f64) -> Option<f64>, outline: Vec<[f64; 2]>) -> Mesh {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = height(x, y).map_or((0.0, 2), |z| (z, 6));
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let buildings = [Building {
            rings: vec![outline],
            kind: Kind::Home,
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        }];
        let relief = Relief::measure(&points, &photo, &buildings, &area);
        build(&relief, &photo, &buildings, &area, [0.0, 0.0, relief.lowest], &Area::EVERYWHERE, false)
    }

    fn square(half: f64) -> Vec<[f64; 2]> {
        vec![[-half, -half], [half, -half], [half, half], [-half, half], [-half, -half]]
    }

    #[test]
    fn a_gable_roof_comes_out_as_two_flat_slopes_meeting_on_a_sharp_ridge() {
        let mesh = scene_of(
            |x, y| (x.abs() < 6.0 && y.abs() < 6.0).then(|| 15.0 - 0.5 * y.abs()),
            square(6.0),
        );

        let roof: Vec<&[f32; 3]> = mesh
            .ground_positions
            .iter()
            .filter(|position| position[0].abs() < 6.01 && position[1].abs() < 6.01 && position[2] > 11.0)
            .collect();
        assert!(roof.len() > 8);
        let count = roof.len() as f32;
        let (mean_across, mean_up) = (
            roof.iter().map(|position| position[1].abs()).sum::<f32>() / count,
            roof.iter().map(|position| position[2]).sum::<f32>() / count,
        );
        let slope = roof.iter().map(|position| (position[1].abs() - mean_across) * (position[2] - mean_up)).sum::<f32>()
            / roof.iter().map(|position| (position[1].abs() - mean_across).powi(2)).sum::<f32>();
        let stray = roof
            .iter()
            .map(|position| (position[2] - (mean_up + slope * (position[1].abs() - mean_across))).abs())
            .fold(0.0_f32, f32::max);
        assert!(stray < 0.05, "roof points stray {stray} m from two flat slopes");
        assert!((slope + 0.5).abs() < 0.05, "the slopes fall {slope} m per meter");
        let ridge = mean_up - slope * mean_across;
        assert!((ridge - 15.0).abs() < 0.2, "the ridge tops out at {ridge} m");
    }

    #[test]
    fn a_roof_overhang_past_the_outline_is_not_left_standing_in_front_of_the_facade_but_a_low_stall_is_kept() {
        let mesh = scene_of(
            |x, y| {
                if x.abs() < 6.0 && y.abs() < 6.0 {
                    Some(12.0)
                } else if (6.0..7.0).contains(&x) && y.abs() < 6.0 {
                    Some(11.5)
                } else if (7.0..12.0).contains(&x) && y.abs() < 3.0 {
                    Some(3.0)
                } else {
                    None
                }
            },
            square(6.0),
        );

        let walls: Vec<&[f32; 3]> = mesh.facades.iter().flat_map(|facade| &facade.positions).collect();
        assert!(!walls.iter().any(|position| position[0] > 6.3 && position[2] > 5.0), "an overhang still stands out");
        assert!(walls.iter().any(|position| position[0] > 8.0 && position[2] > 2.5), "the stall is gone");
    }

    #[test]
    fn a_tall_block_gets_a_cornice_and_a_zinc_mansard_on_its_top_floor() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![
            [-6.0, -6.0],
            [6.0, -6.0],
            [6.0, 6.0],
            [-6.0, 6.0],
            [-6.0, -6.0],
        ]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 {
                    (15.0, 6)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let block = Building {
            rings: outline,
            kind: Kind::Home,
            floors: Some(5.0),
            height: Some(15.0),
            ..Building::default()
        };
        let buildings = [block];

        let relief = Relief::measure(&points, &photo, &buildings, &area);
        let mesh = build(
            &relief,
            &photo,
            &buildings,
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        let heights = |openings: Openings| -> Vec<f32> {
            mesh.facades
                .iter()
                .filter(|facade| facade.look.openings == openings)
                .flat_map(|facade| facade.positions.iter().map(|position| position[2]))
                .collect()
        };
        let mansard = heights(Openings::Mansard);
        let cornice = heights(Openings::Blind);
        assert!(!mansard.is_empty() && mansard.iter().all(|&z| z >= 11.99));
        assert!(!cornice.is_empty() && cornice.iter().all(|&z| (11.49..=12.01).contains(&z)), "cornice at {cornice:?}");
        assert!(
            heights(Openings::Windows)
                .iter()
                .all(|&z| (2.99..=11.51).contains(&z))
        );
    }

    #[test]
    fn shopfronts_fill_the_ground_floor_and_windows_the_floors_above() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![
            [-6.0, -6.0],
            [6.0, -6.0],
            [6.0, 6.0],
            [-6.0, 6.0],
            [-6.0, -6.0],
        ]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 {
                    (9.0, 6)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let shop = Building {
            rings: outline,
            kind: Kind::Shop,
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        };
        let buildings = [shop];

        let relief = Relief::measure(&points, &photo, &buildings, &area);
        let mesh = build(
            &relief,
            &photo,
            &buildings,
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        let heights = |openings: Openings| -> Vec<f32> {
            mesh.facades
                .iter()
                .filter(|facade| facade.look.openings == openings)
                .flat_map(|facade| facade.positions.iter().map(|position| position[2]))
                .collect()
        };
        let shopfronts = heights(Openings::Shopfront);
        let windows = heights(Openings::Windows);
        assert!(!shopfronts.is_empty() && shopfronts.iter().all(|&z| z <= 3.01));
        assert!(!windows.is_empty() && windows.iter().all(|&z| z >= 2.99));
    }

    #[test]
    fn flat_ground_is_drawn_with_few_large_triangles_on_a_plinth_that_closes_its_edges() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let points: Vec<LidarPoint> = (0..80)
            .flat_map(|i| (0..80).map(move |j| (i, j)))
            .map(|(i, j)| LidarPoint {
                position: [
                    -10.0 + (i as f64 + 0.5) * 0.25,
                    -10.0 + (j as f64 + 0.5) * 0.25,
                    0.0,
                ],
                class: 2,
            })
            .collect();

        let relief = Relief::measure(&points, &photo, &[], &area);
        let mesh = build(
            &relief,
            &photo,
            &[],
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        let area_drawn: f32 = mesh
            .ground_triangles
            .iter()
            .map(|triangle| {
                let [a, b, c] = triangle.map(|index| mesh.ground_positions[index as usize]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
            })
            .sum();
        assert!(mesh.ground_triangles.len() < 200);
        assert!((area_drawn - 400.0).abs() < 0.1);
        let below: Vec<_> = mesh
            .painted_positions
            .iter()
            .filter(|position| position[2] < -2.9)
            .collect();
        assert!(
            below
                .iter()
                .all(|position| position[0].abs() > 9.0 || position[1].abs() > 9.0)
        );
        assert!(
            below.iter().any(|position| position[0] < -9.0)
                && below.iter().any(|position| position[0] > 9.0)
        );
        assert!(
            below.iter().any(|position| position[1] < -9.0)
                && below.iter().any(|position| position[1] > 9.0)
        );
    }

    #[test]
    fn a_tree_stands_on_the_ground_as_a_trunk_and_a_crown_colored_like_its_top_on_the_photo() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([60, 110, 50]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                points.push(LidarPoint {
                    position: [x, y, 0.0],
                    class: 2,
                });
                let distance = x.hypot(y);
                if distance < 3.0 {
                    points.push(LidarPoint {
                        position: [x, y, 10.0 - distance],
                        class: 5,
                    });
                }
            }
        }

        let relief = Relief::measure(&points, &photo, &[], &area);
        let mesh = build(
            &relief,
            &photo,
            &[],
            &area,
            [0.0, 0.0, relief.lowest],
            &Area::EVERYWHERE,
            false,
        );

        assert!(
            mesh.ground_positions
                .iter()
                .all(|position| position[2].abs() < 0.01)
        );
        assert!(
            mesh.painted_positions
                .iter()
                .any(|position| position[2] > 9.0)
        );
        assert!(
            mesh.painted_colors
                .iter()
                .any(|color| color[1] > color[0] && color[1] > color[2])
        );
    }

    #[test]
    fn halves_built_side_by_side_cover_the_ground_once_and_share_the_buildings_out() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![
            [-6.0, -6.0],
            [6.0, -6.0],
            [6.0, 6.0],
            [-6.0, 6.0],
            [-6.0, -6.0],
        ]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 {
                    (9.0, 6)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let buildings = [Building {
            rings: outline,
            ..Building::default()
        }];
        let relief = Relief::measure(&points, &photo, &buildings, &area);
        let origin = [0.0, 0.0, relief.lowest];
        let built = |keep: &Area| {
            build(&relief, &photo, &buildings, &area, origin, keep, false)
        };
        let ground = |mesh: &Mesh| -> f64 {
            mesh.ground_triangles
                .iter()
                .map(|triangle| {
                    let [a, b, c] = triangle
                        .map(|index| mesh.ground_positions[index as usize].map(f64::from));
                    ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
                })
                .sum()
        };

        let whole = built(&Area::EVERYWHERE);
        let west = built(&Area {
            max_x: 0.0,
            ..Area::EVERYWHERE
        });
        let east = built(&Area {
            min_x: 0.0,
            ..Area::EVERYWHERE
        });

        assert!(ground(&west) > 100.0 && ground(&east) > 100.0);
        assert!(
            (ground(&west) + ground(&east) - ground(&whole)).abs() < 0.05,
            "west {} + east {} against whole {}",
            ground(&west),
            ground(&east),
            ground(&whole)
        );
        assert_eq!(whole.footprints.len(), 1);
        assert_eq!(west.footprints.len() + east.footprints.len(), 1);
    }

    #[test]
    fn a_steep_roof_slope_takes_its_material_texture_instead_of_the_stretched_photo() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 {
                    (6.0 + (6.0 - x.abs()) * 1.7, 6)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([90, 95, 105]));
        let buildings = [Building {
            rings: outline,
            ..Building::default()
        }];
        let relief = Relief::measure(&points, &photo, &buildings, &area);

        let mesh = build(&relief, &photo, &buildings, &area, [0.0, 0.0, relief.lowest], &Area::EVERYWHERE, false);

        assert!(mesh.roofs.iter().any(|roof| !roof.triangles.is_empty()));
    }

    #[test]
    fn with_roof_textures_a_flat_roof_leaves_the_photo_for_a_flat_roof_covering() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![
            [-6.0, -6.0],
            [6.0, -6.0],
            [6.0, 6.0],
            [-6.0, 6.0],
            [-6.0, -6.0],
        ]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 {
                    (9.0, 6)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([150, 150, 150]));
        let buildings = [Building {
            rings: outline,
            ..Building::default()
        }];
        let relief = Relief::measure(&points, &photo, &buildings, &area);
        let built = |roof_textures: bool| {
            build(
                &relief,
                &photo,
                &buildings,
                &area,
                [0.0, 0.0, relief.lowest],
                &Area::EVERYWHERE,
                roof_textures,
            )
        };

        let photo_roofs = built(false);
        let covered = built(true);

        assert!(photo_roofs.roofs.is_empty());
        assert_eq!(photo_roofs.footprints[0].roof, Some(Roofing::Flat));
        assert_eq!(covered.roofs.len(), 1);
        assert_eq!(covered.roofs[0].roofing, Roofing::Flat);
        assert!(covered.roofs[0].positions.iter().all(|position| position[2] > 8.9));
        assert!(
            covered
                .ground_positions
                .iter()
                .all(|position| position[0].abs() > 5.0 || position[1].abs() > 5.0 || position[2] > 8.9)
        );
    }
}
