use crate::facades::{Look, Style};
use crate::geoplateforme::Building;
use crate::outlines::Outlines;
use crate::relief::{Relief, median};
use crate::scene::{Area, photo_color, sunlight};
use crate::trees::{self, Tree};
use image::RgbImage;
use std::f64::consts::PI;

pub struct Mesh {
    pub ground_positions: Vec<[f32; 3]>,
    pub ground_uvs: Vec<[f32; 2]>,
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
    let lean = relief.lean[0].hypot(relief.lean[1]);
    let toward_plane = (lean >= 0.15).then(|| [-relief.lean[0] / lean, -relief.lean[1] / lean]);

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

    let mut mesh = Mesh {
        ground_positions,
        ground_uvs,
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

            let wall = if rise > 1.5 {
                let [x, y, _] = corners[quad[highest]];
                let middle = [0, 1, 2].map(|axis| quad.iter().map(|&index| corners[index][axis]).sum::<f64>() / 4.0);
                let east = surface.at(middle[0] + 1.5, middle[1]) - surface.at(middle[0] - 1.5, middle[1]);
                let north = surface.at(middle[0], middle[1] + 1.5) - surface.at(middle[0], middle[1] - 1.5);
                let length = east.hypot(north);
                let facing = (length > 0.5).then(|| [-east / length, -north / length]);
                let photo_shows_it = match (facing, toward_plane) {
                    (Some(facing), Some(plane)) => {
                        facing[0] * plane[0] + facing[1] * plane[1] > 0.8
                            && relief.seen_on_photo(middle, surface.cell_size() / lean)
                    }
                    _ => false,
                };
                (!photo_shows_it).then_some(([x, y], middle, facing))
            } else {
                None
            };

            if let Some(([x, y], middle, facing)) = wall {
                let building = relief.building_at(x, y);
                let default_style = Style::of(None);
                let style = building.map_or(&default_style, |index| &styles[index]);
                let base = building
                    .map(|index| bases[index])
                    .filter(|base| base.is_finite())
                    .unwrap_or_else(|| relief.ground.at(middle[0], middle[1]));
                let color = relief.facade_at(x, y).map(|channel| channel * sunlight(facing));
                let (start, along) = match outlines.edge_near([middle[0], middle[1]]) {
                    Some([a, b]) if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.0 => {
                        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                        (a, [(b[0] - a[0]) / length, (b[1] - a[1]) / length])
                    }
                    _ => ([0.0, 0.0], facing.map_or([1.0, 0.0], |[east, north]| [-north, east])),
                };

                let facade = facade_surface(&mut mesh.facades, style.look);
                let first = facade.positions.len() as u32;
                for index in quad {
                    let [px, py, pz] = placed[index];
                    let above = pz - base;
                    let occlusion = 0.7 + 0.3 * (above / 8.0).clamp(0.0, 1.0);
                    facade.positions.push(mesh.ground_positions[index]);
                    facade.uvs.push([
                        (((px - start[0]) * along[0] + (py - start[1]) * along[1]) / 3.0) as f32,
                        (-above / style.floor_height) as f32,
                    ]);
                    facade.colors.push(color.map(|channel| (channel * occlusion / 255.0).clamp(0.0, 1.0) as f32));
                }
                facade.triangles.push([first, first + 1, first + 2]);
                facade.triangles.push([first, first + 2, first + 3]);
            } else {
                let [a, b, c, d] = quad.map(|index| index as u32);
                mesh.ground_triangles.push([a, b, c]);
                mesh.ground_triangles.push([a, c, d]);
            }
        }
    }

    for tree in trees::find(relief) {
        let [photo_x, photo_y] = relief.on_photo([tree.x, tree.y, tree.ground + tree.height]);
        let reach = tree.crown_radius / 2.0;
        let samples: Vec<[u8; 3]> = (-4..=4)
            .flat_map(|i| (-4..=4).map(move |j| (i as f64 * reach / 4.0, j as f64 * reach / 4.0)))
            .map(|(dx, dy)| photo_color(photo, area, photo_x + dx, photo_y + dy))
            .collect();
        add_tree(&mut mesh, &tree, median(&samples), origin);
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

fn add_tree(mesh: &mut Mesh, tree: &Tree, crown_color: [f64; 3], origin: [f64; 3]) {
    let radius = tree.crown_radius;
    let depth = tree.height * 0.35;
    let crown_center = [tree.x, tree.y, tree.ground + tree.height - depth];
    let crown_bottom = tree.ground + tree.height - 2.0 * depth;
    let segments = 8;
    let rings = 4;

    let first = mesh.painted_positions.len() as u32;
    let crown_vertex = |mesh: &mut Mesh, normal: [f64; 3]| {
        let position = [
            crown_center[0] + radius * normal[0],
            crown_center[1] + radius * normal[1],
            crown_center[2] + depth * normal[2],
        ];
        let light = 0.7 + 0.3 * normal[2] + 0.1 * (-(normal[0] + normal[1]) * 0.71).max(0.0);
        paint(mesh, local(position, origin), crown_color.map(|channel| channel * light));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::LidarPoint;
    use image::Rgb;

    fn walls(mesh: &Mesh) -> Vec<[f32; 3]> {
        mesh.facades.iter().flat_map(|facade| facade.positions.iter().copied()).collect()
    }

    #[test]
    fn a_building_edge_becomes_a_facade_wall_while_roofs_and_ground_keep_the_photo() {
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
    }

    #[test]
    fn walls_facing_the_plane_keep_the_photo_and_the_others_get_the_facade_color() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let inside = x.abs() < 5.0 && y.abs() < 5.0;
                let (z, class) = if inside { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_fn(200, 200, |column, row| {
            let x = -20.0 + (column as f64 + 0.5) * 0.2;
            let y = 20.0 - (row as f64 + 0.5) * 0.2;
            if (x - 2.0).abs() < 5.0 && y.abs() < 5.0 { Rgb([255, 255, 255]) } else { Rgb([0, 0, 0]) }
        });

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &photo, &[], &area);

        assert!(walls(&mesh).iter().any(|position| position[0] > 4.0));
        assert!(walls(&mesh).iter().all(|position| position[0] > -4.0 || position[1].abs() > 3.0));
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
