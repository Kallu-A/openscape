use crate::grid::Grid;
use crate::scene::{Area, LidarPoint, photo_color};
use image::{RgbImage, imageops};

pub struct Relief {
    pub ground: Grid,
    pub top: Grid,
    pub top_class: Grid,
    pub photo_top: Grid,
    pub facade: [f64; 3],
    pub lean: [f64; 2],
    pub lowest: f64,
}

impl Relief {
    pub fn measure(points: &[LidarPoint], photo: &RgbImage, area: &Area) -> Self {
        let lowest = points.iter().map(|point| point.position[2]).fold(f64::INFINITY, f64::min);
        let mut ground = Grid::new(area, 10.0);
        let mut top = Grid::new(area, 0.5);
        for point in points {
            let [x, y, z] = point.position;
            if point.class == 2 {
                ground.lower(x, y, z);
            }
            top.raise(x, y, z);
        }
        let mut top_class = Grid::new(area, 0.5);
        for point in points {
            let [x, y, z] = point.position;
            if z >= top.at(x, y) {
                top_class.set(x, y, point.class as f64);
            }
        }
        ground.fill_holes(lowest);
        top.fill_holes(lowest);
        let lean = estimate_lean(&top, &ground, photo, area);
        let mut relief = Self {
            ground,
            top,
            top_class,
            photo_top: Grid::new(area, 0.5),
            facade: [200.0, 188.0, 168.0],
            lean,
            lowest,
        };
        for point in points {
            let [x, y] = relief.on_photo(point.position);
            relief.photo_top.raise(x, y, point.position[2]);
        }

        let facade_samples: Vec<[u8; 3]> = points
            .iter()
            .filter(|point| {
                let [x, y, z] = point.position;
                point.class == 6 && z < relief.top.at(x, y) - 1.5 && relief.seen_on_photo(point.position, 0.5)
            })
            .map(|point| {
                let [x, y] = relief.on_photo(point.position);
                photo_color(photo, area, x, y)
            })
            .collect();
        if facade_samples.len() >= 100 {
            let count = facade_samples.len() as f64;
            relief.facade = [0, 1, 2].map(|channel| {
                facade_samples.iter().map(|sample| sample[channel] as f64).sum::<f64>() / count
            });
        }
        relief
    }

    pub fn on_photo(&self, [x, y, z]: [f64; 3]) -> [f64; 2] {
        let height = z - self.ground.at(x, y);
        [x + self.lean[0] * height, y + self.lean[1] * height]
    }

    pub fn seen_on_photo(&self, position: [f64; 3], tolerance: f64) -> bool {
        let [x, y] = self.on_photo(position);
        let highest = self.photo_top.at(x, y);
        highest.is_nan() || position[2] >= highest - tolerance
    }

    pub fn hidden_color(&self, class: u8) -> [f64; 3] {
        match class {
            3..=5 => [70.0, 95.0, 55.0],
            2 | 9 | 17 => [125.0, 122.0, 115.0],
            _ => self.facade,
        }
    }
}

fn estimate_lean(top: &Grid, ground: &Grid, photo: &RgbImage, area: &Area) -> [f64; 2] {
    let step = top.cell_size();
    let roof_edges: Vec<(f64, f64, f64)> = top
        .cell_centers()
        .filter_map(|(x, y)| {
            let z = top.at(x, y);
            let height = z - ground.at(x, y);
            let drops = [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)]
                .iter()
                .any(|(dx, dy)| z - top.at(x + dx, y + dy) > 2.5);
            (height > 3.0 && drops).then_some((x, y, height))
        })
        .collect();
    if roof_edges.is_empty() {
        return [0.0, 0.0];
    }
    let samples: Vec<_> = roof_edges.iter().step_by(roof_edges.len() / 20_000 + 1).collect();

    let edges = edge_strength(photo);
    let (width, height) = (photo.width() as usize, photo.height() as usize);
    let pixels_per_meter = width as f64 / (area.max_x - area.min_x);
    let score = |lean: [f64; 2]| -> f64 {
        samples
            .iter()
            .map(|&&(x, y, above_ground)| {
                let column = (x + lean[0] * above_ground - area.min_x) * pixels_per_meter;
                let row = (area.max_y - y - lean[1] * above_ground) * pixels_per_meter;
                if column < 0.0 || row < 0.0 || column >= width as f64 || row >= height as f64 {
                    0.0
                } else {
                    edges[row as usize * width + column as usize]
                }
            })
            .sum()
    };

    let mut best = [0.0, 0.0];
    let mut best_score = score(best);
    for east in -40..=40 {
        for north in -40..=40 {
            let lean = [east as f64 * 0.01, north as f64 * 0.01];
            let lean_score = score(lean);
            if lean_score > best_score {
                best = lean;
                best_score = lean_score;
            }
        }
    }
    best
}

fn edge_strength(photo: &RgbImage) -> Vec<f64> {
    let gray = imageops::fast_blur(&imageops::grayscale(photo), 1.0);
    let (width, height) = gray.dimensions();
    let value = |column: u32, row: u32| gray.get_pixel(column, row).0[0] as f64;
    let mut strength = vec![0.0; (width * height) as usize];
    for row in 1..height.saturating_sub(1) {
        for column in 1..width.saturating_sub(1) {
            let east = value(column + 1, row) - value(column - 1, row);
            let south = value(column, row + 1) - value(column, row - 1);
            strength[(row * width + column) as usize] = east.hypot(south);
        }
    }
    strength
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn a_roof_leaning_on_the_photo_is_measured_from_its_edges() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut top = Grid::new(&area, 0.5);
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let z = if x.abs() < 5.0 && y.abs() < 5.0 { 10.0 } else { 0.0 };
                top.raise(x, y, z);
            }
        }
        let mut ground = Grid::new(&area, 10.0);
        ground.fill_holes(0.0);
        let photo = RgbImage::from_fn(200, 200, |column, row| {
            let x = -20.0 + (column as f64 + 0.5) * 0.2;
            let y = 20.0 - (row as f64 + 0.5) * 0.2;
            if (x - 2.0).abs() < 5.0 && y.abs() < 5.0 { Rgb([255, 255, 255]) } else { Rgb([0, 0, 0]) }
        });

        let lean = estimate_lean(&top, &ground, &photo, &area);

        assert!((lean[0] - 0.2).abs() < 0.05, "east lean {}", lean[0]);
        assert!(lean[1].abs() < 0.05, "north lean {}", lean[1]);
    }
}
