use crate::grid::Grid;
use crate::range_reader::RangeReader;
use crate::relief::Relief;
use copc_rs::{Bounds, BoundsSelection, CopcReader, LodSelection, Vector};
use image::RgbImage;
use rayon::prelude::*;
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

pub fn colorize(points: &[LidarPoint], photo: &RgbImage, area: &Area, relief: &Relief) -> Vec<ColoredPoint> {
    let center_x = (area.min_x + area.max_x) / 2.0;
    let center_y = (area.min_y + area.max_y) / 2.0;
    points
        .par_iter()
        .map(|point| {
            let [x, y, z] = point.position;
            let (color, normal) = if relief.seen_on_photo(point.position, 0.5) {
                let [photo_x, photo_y] = relief.on_photo(point.position);
                (photo_color(photo, area, photo_x, photo_y), surface_normal(&relief.top, x, y))
            } else {
                let facing = outward(&relief.top, x, y);
                let light = sunlight(facing);
                let color = relief.hidden_color(point.class, x, y).map(|channel| (channel * light).min(255.0).round() as u8);
                (color, facing.map_or([0.0, 0.0, 1.0], |[east, north]| [east as f32, north as f32, 0.0]))
            };
            ColoredPoint {
                position: [(x - center_x) as f32, (y - center_y) as f32, (z - relief.lowest) as f32],
                normal,
                color,
            }
        })
        .collect()
}

pub fn photo_color(photo: &RgbImage, area: &Area, x: f64, y: f64) -> [u8; 3] {
    let last_column = (photo.width() - 1) as f64;
    let last_row = (photo.height() - 1) as f64;
    let column = ((x - area.min_x) / (area.max_x - area.min_x) * photo.width() as f64).clamp(0.0, last_column);
    let row = ((area.max_y - y) / (area.max_y - area.min_y) * photo.height() as f64).clamp(0.0, last_row);
    photo.get_pixel(column as u32, row as u32).0
}

pub fn snow(photo: &RgbImage) -> RgbImage {
    let snow = [236.0, 240.0, 246.0];
    let mut snowed = photo.clone();
    for pixel in snowed.pixels_mut() {
        pixel.0 = [0, 1, 2].map(|k| (pixel.0[k] as f64 * 0.32 + snow[k] * 0.68).round() as u8);
    }
    snowed
}

pub fn lift_shadows(photo: &RgbImage) -> RgbImage {
    let mut lifted = photo.clone();
    for pixel in lifted.pixels_mut() {
        let [red, green, blue] = pixel.0.map(|channel| channel as f64 / 255.0);
        let luminance = 0.299 * red + 0.587 * green + 0.114 * blue;
        let lift = 0.25 * (1.0 - luminance).powi(4);
        pixel.0 = [red, green, blue].map(|channel| {
            let lifted = luminance + lift + (channel - luminance) * (1.0 - 2.0 * lift);
            (lifted * 255.0).round().clamp(0.0, 255.0) as u8
        });
    }
    lifted
}

pub fn sunlight(facing: Option<[f64; 2]>) -> f64 {
    facing.map_or(0.9, |[east, north]| 0.8 + 0.4 * (-(east + north) * 0.71).max(0.0))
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

        let points = [LidarPoint { position: [1005.5, 2005.5, 150.0], class: 2 }];

        let scene = colorize(&points, &photo, &area, &Relief::measure(&points, &photo, &[], &area));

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

        let scene = colorize(&points, &photo, &area, &Relief::measure(&points, &photo, &[], &area));

        assert_eq!(scene[0].position, [2.0, -3.0, 10.0]);
        assert_eq!(scene[1].position, [0.0, 0.0, 0.0]);
    }

    #[test]
    fn under_snow_a_dark_street_turns_nearly_white_but_keeps_a_trace_of_its_shade() {
        let mut photo = RgbImage::new(2, 1);
        photo.put_pixel(0, 0, Rgb([40, 40, 40]));
        photo.put_pixel(1, 0, Rgb([200, 120, 90]));

        let snowed = snow(&photo);

        let [street, roof] = [snowed.get_pixel(0, 0).0, snowed.get_pixel(1, 0).0];
        assert!(street[0] > 160);
        assert!(roof[0] > street[0]);
    }

    #[test]
    fn a_bluish_shadow_gets_lighter_without_turning_bluer_while_a_sunny_roof_keeps_its_color() {
        let mut photo = RgbImage::new(2, 1);
        photo.put_pixel(0, 0, Rgb([30, 30, 40]));
        photo.put_pixel(1, 0, Rgb([200, 120, 90]));

        let lifted = lift_shadows(&photo);

        let shadow = lifted.get_pixel(0, 0).0;
        assert!(shadow[0] > 50 && shadow[2] > shadow[0] && shadow[2] - shadow[0] <= 10);
        let roof = lifted.get_pixel(1, 0).0;
        assert!(roof.iter().zip([200, 120, 90]).all(|(&lifted, original)| lifted.abs_diff(original) <= 5));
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

        let scene = colorize(&points, &photo, &area, &Relief::measure(&points, &photo, &[], &area));

        assert_eq!(scene[0].color, [255, 0, 0]);
        assert_ne!(scene[points.len() - 1].color, [255, 0, 0]);
    }
}
