use super::{Mesh, local};
use crate::geo::area::Area;
use crate::relief::Relief;

const ROUGH_CELL: f64 = 2.0;
const COLLISION_CELL: f64 = 1.0;

pub fn rough(relief: &Relief, area: &Area, square: &Area, origin: [f64; 3]) -> Mesh {
    let count = |low: f64, high: f64| ((high - low) / ROUGH_CELL).ceil().max(1.0) as usize + 1;
    let (columns, rows) = (
        count(square.min_x, square.max_x),
        count(square.min_y, square.max_y),
    );
    let at = |index: usize, low: f64, high: f64| (low + index as f64 * ROUGH_CELL).min(high);
    let mut mesh = Mesh {
        origin,
        ..Mesh::default()
    };
    for row in 0..rows {
        for column in 0..columns {
            let x = at(column, square.min_x, square.max_x);
            let y = at(row, square.min_y, square.max_y);
            let height = relief.surface.at(x, y).max(relief.crowns.at(x, y));
            let z = if height.is_nan() { origin[2] } else { height };
            mesh.ground_positions.push(local([x, y, z], origin));
            mesh.ground_uvs.push([
                ((x - area.min_x) / (area.max_x - area.min_x)) as f32,
                ((area.max_y - y) / (area.max_y - area.min_y)) as f32,
            ]);
            mesh.ground_colors.push([1.0; 3]);
        }
    }
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let corner = |c: usize, r: usize| (r * columns + c) as u32;
            let [a, b, c, d] = [
                corner(column, row),
                corner(column + 1, row),
                corner(column + 1, row + 1),
                corner(column, row + 1),
            ];
            mesh.ground_triangles.push([a, b, c]);
            mesh.ground_triangles.push([a, c, d]);
        }
    }
    mesh
}

pub fn collision(relief: &Relief, square: &Area, origin: [f64; 3]) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
    let count = |low: f64, high: f64| ((high - low) / COLLISION_CELL).ceil().max(1.0) as usize + 1;
    let (columns, rows) = (count(square.min_x, square.max_x), count(square.min_y, square.max_y));
    let at = |index: usize, low: f64, high: f64| (low + index as f64 * COLLISION_CELL).min(high);
    let positions = (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (row, column)))
        .map(|(row, column)| {
            let (x, y) = (at(column, square.min_x, square.max_x), at(row, square.min_y, square.max_y));
            let height = relief.surface.at(x, y);
            local([x, y, if height.is_nan() { origin[2] } else { height }], origin)
        })
        .collect();
    let corner = |column: usize, row: usize| (row * columns + column) as u32;
    let triangles = (0..rows - 1)
        .flat_map(|row| (0..columns - 1).map(move |column| (row, column)))
        .flat_map(|(row, column)| {
            let [a, b, c, d] = [corner(column, row), corner(column + 1, row), corner(column + 1, row + 1), corner(column, row + 1)];
            [[a, b, c], [a, c, d]]
        })
        .collect();
    (positions, triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lidar::LidarPoint;
    use image::RgbImage;

    #[test]
    fn the_rough_version_covers_its_square_edge_to_edge_with_a_few_large_cells() {
        let area = Area::around(0.0, 0.0, 20.0);
        let points: Vec<LidarPoint> = (0..80)
            .flat_map(|i| (0..80).map(move |j| (i, j)))
            .map(|(i, j)| {
                let x = -20.0 + (i as f64 + 0.5) * 0.5;
                let y = -20.0 + (j as f64 + 0.5) * 0.5;
                let roof = x.abs() < 5.0 && y.abs() < 5.0;
                LidarPoint {
                    position: [x, y, if roof { 112.0 } else { 100.0 }],
                    class: if roof { 6 } else { 2 },
                }
            })
            .collect();
        let relief = Relief::measure(&points, &RgbImage::new(4, 4), &[], &area);
        let square = Area {
            min_x: -15.0,
            min_y: -15.0,
            max_x: 15.0,
            max_y: 15.0,
        };

        let mesh = rough(&relief, &area, &square, [0.0, 0.0, 100.0]);

        let covered: f64 = mesh
            .ground_triangles
            .iter()
            .map(|triangle| {
                let [a, b, c] =
                    triangle.map(|index| mesh.ground_positions[index as usize].map(f64::from));
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
            })
            .sum();
        assert!((covered - 900.0).abs() < 0.01);
        assert_eq!(mesh.ground_positions.len(), 16 * 16);
        assert!(mesh.ground_positions.iter().any(|position| position[2] > 11.0));
        assert!(
            mesh.ground_uvs
                .iter()
                .all(|uv| uv.iter().all(|&value| (0.12..=0.88).contains(&value)))
        );

        let (positions, triangles) = collision(&relief, &square, [0.0, 0.0, 100.0]);
        assert_eq!(positions.len(), 31 * 31);
        assert_eq!(triangles.len(), 30 * 30 * 2);
        assert!(positions.iter().any(|position| position[2] > 11.0));
    }
}
