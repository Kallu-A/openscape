use crate::grid::Grid;
use crate::range_reader::RangeReader;
use crate::relief;
use copc_rs::{Bounds, BoundsSelection, CopcReader, LodSelection, Vector};
use image::RgbImage;
use std::error::Error;

pub struct Area {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl Area {
    pub fn around(x: f64, y: f64, radius: f64) -> Self {
        Self {
            min_x: x - radius,
            min_y: y - radius,
            max_x: x + radius,
            max_y: y + radius,
        }
    }
}

pub struct LidarPoint {
    pub position: [f64; 3],
    pub class: u8,
}

pub struct ColoredPoint {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color: [u8; 3],
}

pub fn read_points(url: &str, area: &Area) -> Result<Vec<LidarPoint>, Box<dyn Error>> {
    let mut reader = CopcReader::new(RangeReader::open(url)?)?;
    let tile = reader.header().bounds();
    let bounds = Bounds {
        min: Vector { x: area.min_x, y: area.min_y, z: tile.min.z },
        max: Vector { x: area.max_x, y: area.max_y, z: tile.max.z },
    };
    let mut points = Vec::new();
    for point in reader.points(LodSelection::All, BoundsSelection::Within(bounds))? {
        let point = point?;
        let class = u8::from(point.classification);
        if matches!(class, 7 | 18 | 65 | 66) {
            continue;
        }
        points.push(LidarPoint { position: [point.x, point.y, point.z], class });
    }
    Ok(points)
}

pub fn colorize(points: &[LidarPoint], photo: &RgbImage, area: &Area) -> Vec<ColoredPoint> {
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
    ground.fill_holes(lowest);
    top.fill_holes(lowest);

    let lean = relief::estimate_lean(&top, &ground, photo, area);
    println!(
        "roofs lean {:.2} m east and {:.2} m north per meter of height on the photo",
        lean[0], lean[1]
    );
    let on_photo: Vec<[f64; 2]> = points
        .iter()
        .map(|point| {
            let [x, y, z] = point.position;
            let height = z - ground.at(x, y);
            [x + lean[0] * height, y + lean[1] * height]
        })
        .collect();
    let mut seen_from_above = Grid::new(area, 0.5);
    for (point, &[x, y]) in points.iter().zip(&on_photo) {
        seen_from_above.raise(x, y, point.position[2]);
    }

    let center_x = (area.min_x + area.max_x) / 2.0;
    let center_y = (area.min_y + area.max_y) / 2.0;
    points
        .iter()
        .zip(&on_photo)
        .map(|(point, &[photo_x, photo_y])| {
            let [x, y, z] = point.position;
            let hidden = z < seen_from_above.at(photo_x, photo_y) - 0.5;
            let (color, normal) = if hidden {
                let facing = outward(&top, x, y);
                let light = facing.map_or(0.75, |[east, north]| 0.6 + 0.4 * (-(east + north) * 0.71).max(0.0));
                let color = hidden_color(point.class).map(|channel| (channel * light).round() as u8);
                (color, facing.map_or([0.0, 0.0, 1.0], |[east, north]| [east as f32, north as f32, 0.0]))
            } else {
                (photo_color(photo, area, photo_x, photo_y), surface_normal(&top, x, y))
            };
            ColoredPoint {
                position: [(x - center_x) as f32, (y - center_y) as f32, (z - lowest) as f32],
                normal,
                color,
            }
        })
        .collect()
}

fn photo_color(photo: &RgbImage, area: &Area, x: f64, y: f64) -> [u8; 3] {
    let last_column = (photo.width() - 1) as f64;
    let last_row = (photo.height() - 1) as f64;
    let column = ((x - area.min_x) / (area.max_x - area.min_x) * photo.width() as f64).clamp(0.0, last_column);
    let row = ((area.max_y - y) / (area.max_y - area.min_y) * photo.height() as f64).clamp(0.0, last_row);
    photo.get_pixel(column as u32, row as u32).0
}

fn hidden_color(class: u8) -> [f64; 3] {
    match class {
        3..=5 => [70.0, 95.0, 55.0],
        2 | 9 | 17 => [125.0, 122.0, 115.0],
        _ => [200.0, 188.0, 168.0],
    }
}

fn outward(top: &Grid, x: f64, y: f64) -> Option<[f64; 2]> {
    let step = top.cell_size();
    let east = top.at(x + step, y) - top.at(x - step, y);
    let north = top.at(x, y + step) - top.at(x, y - step);
    let length = east.hypot(north);
    (length > 0.5).then(|| [-east / length, -north / length])
}

fn surface_normal(top: &Grid, x: f64, y: f64) -> [f32; 3] {
    let step = top.cell_size();
    let slope_east = (top.at(x + step, y) - top.at(x - step, y)) / (2.0 * step);
    let slope_north = (top.at(x, y + step) - top.at(x, y - step)) / (2.0 * step);
    if slope_east.hypot(slope_north) < 2.0 {
        let length = (slope_east * slope_east + slope_north * slope_north + 1.0).sqrt();
        [(-slope_east / length) as f32, (-slope_north / length) as f32, (1.0 / length) as f32]
    } else {
        [0.0, 0.0, 1.0]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn a_point_takes_the_color_of_the_aerial_photo_right_above_it() {
        let area = Area::around(1000.0, 2000.0, 10.0);
        let mut photo = RgbImage::from_pixel(20, 20, Rgb([0, 0, 0]));
        photo.put_pixel(15, 4, Rgb([200, 80, 40]));

        let scene = colorize(&[LidarPoint { position: [1005.5, 2005.5, 150.0], class: 2 }], &photo, &area);

        assert_eq!(scene[0].color, [200, 80, 40]);
    }

    #[test]
    fn the_scene_is_centered_on_the_address_with_its_lowest_point_at_zero() {
        let area = Area::around(1000.0, 2000.0, 10.0);
        let photo = RgbImage::new(4, 4);
        let points = [
            LidarPoint { position: [1002.0, 1997.0, 150.0], class: 6 },
            LidarPoint { position: [1000.0, 2000.0, 140.0], class: 2 },
        ];

        let scene = colorize(&points, &photo, &area);

        assert_eq!(scene[0].position, [2.0, -3.0, 10.0]);
        assert_eq!(scene[1].position, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn a_wall_under_the_roof_edge_gets_a_facade_color_instead_of_the_photo() {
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
        points.push(LidarPoint { position: [-0.1, 0.1, 4.0], class: 6 });

        let scene = colorize(&points, &photo, &area);

        assert_eq!(scene[0].color, [255, 0, 0]);
        assert_ne!(scene[points.len() - 1].color, [255, 0, 0]);
    }
}
