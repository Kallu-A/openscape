use super::{Horizon, local};
use crate::geo::area::Area;
use crate::geo::grid::Grid;
use image::RgbImage;

pub fn horizon(
    wide: &Area,
    terrain: &Grid,
    photo: RgbImage,
    scene: &Area,
    origin: [f64; 3],
) -> Horizon {
    let cell = terrain.cell_size();
    let (columns, rows) = (terrain.columns(), terrain.rows());
    let centers: Vec<(f64, f64)> = terrain.cell_centers().collect();
    let positions: Vec<[f32; 3]> = centers
        .iter()
        .map(|&(x, y)| local([x, y, terrain.at(x, y) - 0.5], origin))
        .collect();
    let uvs = centers
        .iter()
        .map(|&(x, y)| {
            [
                ((x - wide.min_x) / (wide.max_x - wide.min_x)) as f32,
                ((wide.max_y - y) / (wide.max_y - wide.min_y)) as f32,
            ]
        })
        .collect();
    let mut triangles = Vec::new();
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let (x, y) = centers[row * columns + column];
            let (middle_x, middle_y) = (x + cell / 2.0, y + cell / 2.0);
            let in_scene = middle_x > scene.min_x
                && middle_x < scene.max_x
                && middle_y > scene.min_y
                && middle_y < scene.max_y;
            if in_scene {
                continue;
            }
            let [a, b, c, d] = [
                row * columns + column,
                row * columns + column + 1,
                (row + 1) * columns + column + 1,
                (row + 1) * columns + column,
            ]
            .map(|index| index as u32);
            triangles.push([a, b, c]);
            triangles.push([a, c, d]);
        }
    }
    Horizon {
        photo,
        colors: vec![[1.0; 3]; positions.len()],
        positions,
        uvs,
        triangles,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_landscape_around_leaves_a_hole_where_the_detailed_scene_stands() {
        let wide = Area::around(0.0, 0.0, 1000.0);
        let mut terrain = Grid::new(&wide, 100.0);
        terrain.fill_holes(150.0);
        let scene = Area::around(0.0, 0.0, 200.0);

        let horizon = horizon(
            &wide,
            &terrain,
            RgbImage::new(2, 2),
            &scene,
            [0.0, 0.0, 100.0],
        );

        let full = (terrain.columns() - 1) * (terrain.rows() - 1) * 2;
        assert!(horizon.triangles.len() < full);
        assert!(
            horizon
                .triangles
                .iter()
                .flatten()
                .all(|&vertex| (horizon.positions[vertex as usize][2] - 49.5).abs() < 0.01)
        );
        let in_hole = |[east, north, _]: [f32; 3]| east.abs() < 150.0 && north.abs() < 150.0;
        assert!(horizon.triangles.iter().all(|triangle| {
            !triangle
                .iter()
                .all(|&vertex| in_hole(horizon.positions[vertex as usize]))
        }));
    }
}
