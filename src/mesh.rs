use crate::relief::Relief;
use crate::scene::{Area, hidden_color, sunlight};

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

            if rise > 1.5 && !matches!(class, 3..=5) {
                let east = (heights[1] + heights[2] - heights[0] - heights[3]) / 2.0;
                let north = (heights[2] + heights[3] - heights[0] - heights[1]) / 2.0;
                let length = east.hypot(north);
                let facing = (length > 0.0).then(|| [-east / length, -north / length]);
                let color = hidden_color(6).map(|channel| (channel * sunlight(facing) / 255.0) as f32);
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

        let mesh = build(&Relief::measure(&points, &photo, &area), &area);

        assert!(!mesh.wall_triangles.is_empty());
        assert!(mesh.wall_positions.iter().all(|position| position[0].abs() < 1.0));
        assert!(mesh.ground_triangles.len() > 10 * mesh.wall_triangles.len());
    }
}
