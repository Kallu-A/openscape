use crate::relief::Relief;
use crate::scene::{Area, sunlight};

pub struct Mesh {
    pub ground_positions: Vec<[f32; 3]>,
    pub ground_uvs: Vec<[f32; 2]>,
    pub ground_triangles: Vec<[u32; 3]>,
    pub wall_positions: Vec<[f32; 3]>,
    pub wall_colors: Vec<[f32; 3]>,
    pub wall_triangles: Vec<[u32; 3]>,
}

pub fn build(relief: &Relief, area: &Area) -> Mesh {
    let top = &relief.top;
    let columns = top.columns();
    let center_x = (area.min_x + area.max_x) / 2.0;
    let center_y = (area.min_y + area.max_y) / 2.0;
    let corners: Vec<[f64; 3]> = top.cell_centers().map(|(x, y)| [x, y, top.at(x, y)]).collect();
    let lean = relief.lean[0].hypot(relief.lean[1]);
    let toward_plane = (lean >= 0.15).then(|| [-relief.lean[0] / lean, -relief.lean[1] / lean]);

    let ground_positions = corners
        .iter()
        .map(|&[x, y, z]| [(x - center_x) as f32, (y - center_y) as f32, (z - relief.lowest) as f32])
        .collect();
    let ground_uvs = corners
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
        wall_positions: Vec::new(),
        wall_colors: Vec::new(),
        wall_triangles: Vec::new(),
    };
    for row in 0..top.rows() - 1 {
        for column in 0..columns - 1 {
            let quad = [
                row * columns + column,
                row * columns + column + 1,
                (row + 1) * columns + column + 1,
                (row + 1) * columns + column,
            ];
            let heights = quad.map(|index| corners[index][2]);
            let highest = (0..4).max_by(|&a, &b| heights[a].total_cmp(&heights[b])).unwrap_or(0);
            let [x, y, _] = corners[quad[highest]];
            let class = relief.top_class.at(x, y) as u8;
            let rise = heights[highest] - heights.iter().copied().fold(f64::INFINITY, f64::min);

            let middle = [0, 1, 2].map(|axis| quad.iter().map(|&index| corners[index][axis]).sum::<f64>() / 4.0);
            let east = top.at(middle[0] + 1.5, middle[1]) - top.at(middle[0] - 1.5, middle[1]);
            let north = top.at(middle[0], middle[1] + 1.5) - top.at(middle[0], middle[1] - 1.5);
            let length = east.hypot(north);
            let facing = (length > 0.5).then(|| [-east / length, -north / length]);
            let photo_shows_it = match (facing, toward_plane) {
                (Some(facing), Some(plane)) => {
                    !matches!(class, 3..=5)
                        && facing[0] * plane[0] + facing[1] * plane[1] > 0.8
                        && relief.seen_on_photo(middle, top.cell_size() / lean)
                }
                _ => false,
            };

            if rise > 1.5 && !photo_shows_it {
                let color = relief
                    .hidden_color(class, x, y)
                    .map(|channel| (channel * sunlight(facing) / 255.0).min(1.0) as f32);
                let first = mesh.wall_positions.len() as u32;
                for index in quad {
                    mesh.wall_positions.push(mesh.ground_positions[index]);
                    mesh.wall_colors.push(color);
                }
                mesh.wall_triangles.push([first, first + 1, first + 2]);
                mesh.wall_triangles.push([first, first + 2, first + 3]);
            } else {
                let [a, b, c, d] = quad.map(|index| index as u32);
                mesh.ground_triangles.push([a, b, c]);
                mesh.ground_triangles.push([a, c, d]);
            }
        }
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::LidarPoint;
    use image::{Rgb, RgbImage};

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

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &area);

        assert!(!mesh.wall_triangles.is_empty());
        assert!(mesh.wall_positions.iter().all(|position| position[0].abs() < 1.0));
        assert!(mesh.ground_triangles.len() > 10 * mesh.wall_triangles.len());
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

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &area);

        assert!(mesh.wall_positions.iter().any(|position| position[0] > 4.0));
        assert!(mesh.wall_positions.iter().all(|position| position[0] > -4.0 || position[1].abs() > 3.0));
    }
}
