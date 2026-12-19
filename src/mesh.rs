use crate::facades::{Look, Openings, Style};
use crate::geoplateforme::Building;
use crate::grid::Grid;
use crate::outlines::Outlines;
use crate::relief::{Relief, median};
use crate::scene::{Area, photo_color, sunlight};
use crate::trees::{self, Tree};
use image::RgbImage;
use std::f64::consts::PI;

pub struct Mesh {
    pub ground_positions: Vec<[f32; 3]>,
    pub ground_uvs: Vec<[f32; 2]>,
    pub ground_colors: Vec<[f32; 3]>,
    pub ground_triangles: Vec<[u32; 3]>,
    pub painted_positions: Vec<[f32; 3]>,
    pub painted_colors: Vec<[f32; 3]>,
    pub painted_triangles: Vec<[u32; 3]>,
    pub facades: Vec<FacadeSurface>,
}

pub struct FacadeSurface {
    pub look: Look,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

pub fn build(relief: &Relief, photo: &RgbImage, buildings: &[Building], area: &Area) -> Mesh {
    let surface = &relief.surface;
    let columns = surface.columns();
    let origin = [(area.min_x + area.max_x) / 2.0, (area.min_y + area.max_y) / 2.0, relief.lowest];
    let corners: Vec<[f64; 3]> = surface.cell_centers().map(|(x, y)| [x, y, surface.at(x, y)]).collect();

    let outlines = Outlines::new(buildings);
    let styles: Vec<Style> = buildings.iter().map(|building| Style::of(Some(building))).collect();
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
        .iter()
        .map(|&[x, y, z]| {
            let light = openness(surface, x, y, z);
            let tint = if relief.water.at(x, y).is_nan() { [1.0, 1.0, 1.0] } else { [0.82, 0.92, 1.0] };
            tint.map(|channel| (channel * light) as f32)
        })
        .collect();

    let mut mesh = Mesh {
        ground_positions,
        ground_uvs,
        ground_colors,
        ground_triangles: Vec::new(),
        painted_positions: Vec::new(),
        painted_colors: Vec::new(),
        painted_triangles: Vec::new(),
        facades: Vec::new(),
    };
    for row in 0..surface.rows() - 1 {
        for column in 0..columns - 1 {
            let quad = [
                row * columns + column,
                row * columns + column + 1,
                (row + 1) * columns + column + 1,
                (row + 1) * columns + column,
            ];
            let heights = quad.map(|index| corners[index][2]);
            let highest = (0..4).max_by(|&a, &b| heights[a].total_cmp(&heights[b])).unwrap_or(0);
            let rise = heights[highest] - heights.iter().copied().fold(f64::INFINITY, f64::min);

            let wall = (rise > 1.5).then(|| {
                let [x, y, _] = corners[quad[highest]];
                let middle = [0, 1, 2].map(|axis| quad.iter().map(|&index| corners[index][axis]).sum::<f64>() / 4.0);
                let east = surface.at(middle[0] + 1.5, middle[1]) - surface.at(middle[0] - 1.5, middle[1]);
                let north = surface.at(middle[0], middle[1] + 1.5) - surface.at(middle[0], middle[1] - 1.5);
                let length = east.hypot(north);
                let facing = (length > 0.5).then(|| [-east / length, -north / length]);
                ([x, y], middle, facing)
            });

            if let Some(([x, y], middle, facing)) = wall {
                let building = relief.building_at(x, y);
                let default_style = Style::of(None);
                let style = building.map_or(&default_style, |index| &styles[index]);
                let base = building
                    .map(|index| bases[index])
                    .filter(|base| base.is_finite())
                    .unwrap_or_else(|| relief.ground.at(middle[0], middle[1]));
                let (start, along, facing) = match outlines.edge_near([middle[0], middle[1]]) {
                    Some([a, b]) if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.0 => {
                        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                        let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
                        let away_from_roof = (middle[0] - x) * along[1] - (middle[1] - y) * along[0];
                        let side = if away_from_roof < 0.0 { -1.0 } else { 1.0 };
                        (a, along, Some([side * along[1], -side * along[0]]))
                    }
                    _ => ([0.0, 0.0], facing.map_or([1.0, 0.0], |[east, north]| [-north, east]), facing),
                };
                let color = relief.facade_at(x, y).map(|channel| channel * sunlight(facing) * style.tint);

                let quad_corners = quad.map(|index| placed[index]);
                let foot = quad_corners.iter().map(|corner| corner[2]).fold(f64::INFINITY, f64::min);
                let street_facade =
                    foot - relief.ground.at(middle[0], middle[1]) < 2.0 && heights[highest] - foot >= 4.0;
                let look = if street_facade { style.look } else { style.look.with_openings(Openings::Blind) };
                let (street_level, upper_floors) = if style.shops && street_facade {
                    let shopfront = style.look.with_openings(Openings::Shopfront);
                    let (below, above) = split_at_height(&quad_corners, base + style.floor_height);
                    (Some((shopfront, below)), above)
                } else {
                    (None, quad_corners.to_vec())
                };
                for (look, polygon) in street_level.into_iter().chain([(look, upper_floors)]) {
                    if polygon.len() < 3 {
                        continue;
                    }
                    let facade = facade_surface(&mut mesh.facades, look);
                    let first = facade.positions.len() as u32;
                    for &[px, py, pz] in &polygon {
                        let above = pz - base;
                        let occlusion = 0.7 + 0.3 * (above / 8.0).clamp(0.0, 1.0);
                        facade.positions.push(local([px, py, pz], origin));
                        facade.uvs.push([
                            (((px - start[0]) * along[0] + (py - start[1]) * along[1]) / style.bay_width) as f32,
                            (-above / style.floor_height) as f32,
                        ]);
                        facade.colors.push(color.map(|channel| (channel * occlusion / 255.0).clamp(0.0, 1.0) as f32));
                    }
                    for corner in 1..polygon.len() as u32 - 1 {
                        facade.triangles.push([first, first + corner, first + corner + 1]);
                    }
                }
            } else {
                let [a, b, c, d] = quad.map(|index| index as u32);
                mesh.ground_triangles.push([a, b, c]);
                mesh.ground_triangles.push([a, c, d]);
            }
        }
    }

    add_plinth(&mut mesh, columns, surface.rows());

    for tree in trees::find(relief) {
        let [photo_x, photo_y] = relief.on_photo([tree.x, tree.y, tree.ground + tree.height]);
        let reach = tree.crown_radius / 2.0;
        let samples: Vec<[u8; 3]> = (-4..=4)
            .flat_map(|i| (-4..=4).map(move |j| (i as f64 * reach / 4.0, j as f64 * reach / 4.0)))
            .map(|(dx, dy)| photo_color(photo, area, photo_x + dx, photo_y + dy))
            .collect();
        add_tree(&mut mesh, &tree, leafy(median(&samples)), origin);
    }
    mesh
}

fn facade_surface(facades: &mut Vec<FacadeSurface>, look: Look) -> &mut FacadeSurface {
    let index = match facades.iter().position(|facade| facade.look == look) {
        Some(index) => index,
        None => {
            facades.push(FacadeSurface {
                look,
                positions: Vec::new(),
                uvs: Vec::new(),
                colors: Vec::new(),
                triangles: Vec::new(),
            });
            facades.len() - 1
        }
    };
    &mut facades[index]
}

fn local([x, y, z]: [f64; 3], origin: [f64; 3]) -> [f32; 3] {
    [(x - origin[0]) as f32, (y - origin[1]) as f32, (z - origin[2]) as f32]
}

fn paint(mesh: &mut Mesh, position: [f32; 3], color: [f64; 3]) {
    mesh.painted_positions.push(position);
    mesh.painted_colors.push(color.map(|channel| (channel / 255.0).clamp(0.0, 1.0) as f32));
}

fn openness(surface: &Grid, x: f64, y: f64, z: f64) -> f64 {
    let blocked: f64 = (0..8)
        .map(|direction| {
            let angle = direction as f64 * PI / 4.0;
            let steepest = [1.0, 2.0, 4.0, 8.0]
                .iter()
                .map(|&distance| (surface.at(x + angle.cos() * distance, y + angle.sin() * distance) - z) / distance)
                .filter(|slope| !slope.is_nan())
                .fold(0.0, f64::max);
            steepest.atan() / (PI / 2.0)
        })
        .sum();
    (1.0 - 0.6 * blocked / 8.0).clamp(0.5, 1.0)
}

fn split_at_height(polygon: &[[f64; 3]], level: f64) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let mut below = Vec::new();
    let mut above = Vec::new();
    for (index, &current) in polygon.iter().enumerate() {
        let next = polygon[(index + 1) % polygon.len()];
        if current[2] < level {
            below.push(current);
        } else {
            above.push(current);
        }
        if (current[2] < level) != (next[2] < level) {
            let t = (level - current[2]) / (next[2] - current[2]);
            let crossing = [0, 1, 2].map(|axis| current[axis] + t * (next[axis] - current[axis]));
            below.push(crossing);
            above.push(crossing);
        }
    }
    (below, above)
}

fn add_plinth(mesh: &mut Mesh, columns: usize, rows: usize) {
    let base = -3.0;
    let border: Vec<usize> = (0..columns)
        .chain((1..rows).map(|row| row * columns + columns - 1))
        .chain((0..columns - 1).rev().map(|column| (rows - 1) * columns + column))
        .chain((1..rows - 1).rev().map(|row| row * columns))
        .collect();

    let first = mesh.painted_positions.len() as u32;
    for &index in &border {
        let [x, y, z] = mesh.ground_positions[index];
        paint(mesh, [x, y, z], [95.0, 88.0, 78.0]);
        paint(mesh, [x, y, base], [45.0, 42.0, 38.0]);
    }
    let count = border.len() as u32;
    for side in 0..count {
        let next = (side + 1) % count;
        let (top, bottom) = (first + 2 * side, first + 2 * side + 1);
        let (next_top, next_bottom) = (first + 2 * next, first + 2 * next + 1);
        mesh.painted_triangles.push([top, bottom, next_bottom]);
        mesh.painted_triangles.push([top, next_bottom, next_top]);
    }
    let corners = [0, columns - 1, columns + rows - 2, 2 * columns + rows - 3].map(|corner| first + 2 * corner as u32 + 1);
    mesh.painted_triangles.push([corners[0], corners[2], corners[1]]);
    mesh.painted_triangles.push([corners[0], corners[3], corners[2]]);
}

fn leafy(photo_color: [f64; 3]) -> [f64; 3] {
    let foliage = [70.0, 100.0, 55.0];
    let brightness = photo_color.iter().sum::<f64>() / foliage.iter().sum::<f64>();
    [0, 1, 2].map(|channel| 0.4 * photo_color[channel] + 0.6 * foliage[channel] * brightness)
}

fn add_tree(mesh: &mut Mesh, tree: &Tree, crown_color: [f64; 3], origin: [f64; 3]) {
    let radius = tree.crown_radius;
    let depth = tree.height * 0.35;
    let crown_center = [tree.x, tree.y, tree.ground + tree.height - depth];
    let crown_bottom = tree.ground + tree.height - 2.0 * depth;

    let chance = ((tree.x * 12.9898 + tree.y * 78.233).sin() * 43758.5453).fract().abs();
    let side_lobes = if radius < 2.0 || chance < 0.4 {
        0
    } else if chance < 0.75 {
        1
    } else {
        2
    };
    if side_lobes == 0 {
        add_crown_lobe(mesh, crown_center, radius, depth, crown_color, origin);
    } else {
        add_crown_lobe(mesh, crown_center, 0.8 * radius, depth, crown_color, origin);
        for lobe in 0..side_lobes {
            let azimuth = chance * 2.0 * PI + lobe as f64 * 2.0 * PI / 3.0;
            let center = [
                crown_center[0] + 0.4 * radius * azimuth.cos(),
                crown_center[1] + 0.4 * radius * azimuth.sin(),
                crown_center[2] - 0.2 * depth,
            ];
            let shade = 0.9 + 0.1 * lobe as f64;
            add_crown_lobe(mesh, center, 0.6 * radius, 0.75 * depth, crown_color.map(|channel| channel * shade), origin);
        }
    }

    let trunk_radius = 0.15 + 0.01 * tree.height;
    let first = mesh.painted_positions.len() as u32;
    for z in [tree.ground, crown_bottom] {
        for side in 0..6 {
            let azimuth = side as f64 * PI / 3.0;
            let outward = [azimuth.cos(), azimuth.sin()];
            let position = [tree.x + trunk_radius * outward[0], tree.y + trunk_radius * outward[1], z];
            paint(mesh, local(position, origin), [95.0, 75.0, 55.0].map(|channel| channel * sunlight(Some(outward))));
        }
    }
    for side in 0..6 {
        let next = (side + 1) % 6;
        mesh.painted_triangles.push([first + side, first + next, first + 6 + next]);
        mesh.painted_triangles.push([first + side, first + 6 + next, first + 6 + side]);
    }
}

fn add_crown_lobe(mesh: &mut Mesh, center: [f64; 3], radius: f64, depth: f64, color: [f64; 3], origin: [f64; 3]) {
    let segments = 8;
    let rings = 4;

    let first = mesh.painted_positions.len() as u32;
    let crown_vertex = |mesh: &mut Mesh, normal: [f64; 3]| {
        let position = [
            center[0] + radius * normal[0],
            center[1] + radius * normal[1],
            center[2] + depth * normal[2],
        ];
        let light = 0.35 + 0.65 * ((normal[2] + 1.0) / 2.0).powf(0.7) + 0.1 * (-(normal[0] + normal[1]) * 0.71).max(0.0);
        paint(mesh, local(position, origin), color.map(|channel| channel * light));
    };
    crown_vertex(mesh, [0.0, 0.0, 1.0]);
    for ring in 1..=rings {
        let polar = ring as f64 * PI / (rings + 1) as f64;
        for segment in 0..segments {
            let azimuth = segment as f64 * 2.0 * PI / segments as f64;
            crown_vertex(
                mesh,
                [polar.sin() * azimuth.cos(), polar.sin() * azimuth.sin(), polar.cos()],
            );
        }
    }
    crown_vertex(mesh, [0.0, 0.0, -1.0]);

    let ring_start = |ring: u32| first + 1 + (ring - 1) * segments;
    let bottom = first + 1 + rings * segments;
    for segment in 0..segments {
        let next = (segment + 1) % segments;
        mesh.painted_triangles.push([first, ring_start(1) + segment, ring_start(1) + next]);
        for ring in 1..rings {
            let (upper, lower) = (ring_start(ring), ring_start(ring + 1));
            mesh.painted_triangles.push([upper + segment, lower + segment, lower + next]);
            mesh.painted_triangles.push([upper + segment, lower + next, upper + next]);
        }
        mesh.painted_triangles.push([bottom, ring_start(rings) + next, ring_start(rings) + segment]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::LidarPoint;
    use image::Rgb;

    fn walls(mesh: &Mesh) -> Vec<[f32; 3]> {
        mesh.facades.iter().flat_map(|facade| facade.positions.iter().copied()).collect()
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
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &photo, &[], &area);

        assert!(!walls(&mesh).is_empty());
        assert!(walls(&mesh).iter().all(|position| position[0].abs() < 1.0));
        assert!(mesh.ground_triangles.len() > 5 * walls(&mesh).len());
        let light_at = |x: f32| {
            mesh.ground_positions
                .iter()
                .zip(&mesh.ground_colors)
                .find(|(position, _)| (position[0] - x).abs() < 0.01 && (position[1] - 0.25).abs() < 0.01)
                .map(|(_, color)| color[0])
                .unwrap()
        };
        assert!(light_at(0.75) < light_at(8.75) - 0.1);
    }

    #[test]
    fn a_step_between_two_roofs_stays_a_blind_wall_while_the_street_facades_get_windows() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let inside = x.abs() < 6.0 && y.abs() < 6.0;
                let (z, class) = match (inside, x < 0.0) {
                    (true, true) => (15.0, 6),
                    (true, false) => (9.0, 6),
                    _ => (0.0, 2),
                };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let flats = Building {
            rings: outline,
            usage: "Résidentiel".to_string(),
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        };
        let buildings = [flats];

        let mesh = build(&Relief::measure(&points, &photo, &buildings, &area), &photo, &buildings, &area);

        let heights = |openings: Openings| -> Vec<f32> {
            mesh.facades
                .iter()
                .filter(|facade| facade.look.openings == openings)
                .flat_map(|facade| facade.positions.iter().map(|position| position[2]))
                .collect()
        };
        let blind = heights(Openings::Blind);
        assert!(!blind.is_empty() && blind.iter().all(|&z| z > 8.9));
        assert!(heights(Openings::Windows).iter().any(|&z| z < 1.0));
    }

    #[test]
    fn walls_stand_straight_on_the_building_outline_instead_of_in_steps() {
        let area = Area::around(0.0, 0.0, 20.0);
        let (sin, cos) = 0.5_f64.sin_cos();
        let turn = |x: f64, y: f64| [x * cos - y * sin, x * sin + y * cos];
        let outline = vec![vec![turn(-6.0, -6.0), turn(6.0, -6.0), turn(6.0, 6.0), turn(-6.0, 6.0), turn(-6.0, -6.0)]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let [along, across] = [x * cos + y * sin, -x * sin + y * cos];
                let inside = along.abs() < 6.0 && across.abs() < 6.0;
                let (z, class) = if inside { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let buildings = [Building { rings: outline, ..Building::default() }];

        let mesh = build(&Relief::measure(&points, &photo, &buildings, &area), &photo, &buildings, &area);

        assert!(!walls(&mesh).is_empty());
        assert!(walls(&mesh).iter().all(|position| {
            let [along, across] = [
                position[0] as f64 * cos + position[1] as f64 * sin,
                -(position[0] as f64) * sin + position[1] as f64 * cos,
            ];
            (along.abs() - 6.0).abs() < 0.01 || (across.abs() - 6.0).abs() < 0.01
        }));
    }

    #[test]
    fn shopfronts_fill_the_ground_floor_and_windows_the_floors_above() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 { (9.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let shop = Building {
            rings: outline,
            usage: "Commercial et services".to_string(),
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        };
        let buildings = [shop];

        let mesh = build(&Relief::measure(&points, &photo, &buildings, &area), &photo, &buildings, &area);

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
    fn the_scene_stands_on_a_plinth_that_closes_its_edges_below_the_lowest_point() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let points: Vec<LidarPoint> = (0..80)
            .flat_map(|i| (0..80).map(move |j| (i, j)))
            .map(|(i, j)| LidarPoint {
                position: [-10.0 + (i as f64 + 0.5) * 0.25, -10.0 + (j as f64 + 0.5) * 0.25, 0.0],
                class: 2,
            })
            .collect();

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &photo, &[], &area);

        let below: Vec<_> = mesh.painted_positions.iter().filter(|position| position[2] < -2.9).collect();
        assert!(below.iter().all(|position| position[0].abs() > 9.0 || position[1].abs() > 9.0));
        assert!(below.iter().any(|position| position[0] < -9.0) && below.iter().any(|position| position[0] > 9.0));
        assert!(below.iter().any(|position| position[1] < -9.0) && below.iter().any(|position| position[1] > 9.0));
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
                points.push(LidarPoint { position: [x, y, 0.0], class: 2 });
                let distance = x.hypot(y);
                if distance < 3.0 {
                    points.push(LidarPoint { position: [x, y, 10.0 - distance], class: 5 });
                }
            }
        }

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &photo, &[], &area);

        assert!(mesh.ground_positions.iter().all(|position| position[2].abs() < 0.01));
        assert!(mesh.painted_positions.iter().any(|position| position[2] > 9.0));
        assert!(mesh.painted_colors.iter().any(|color| color[1] > color[0] && color[1] > color[2]));
    }
}
