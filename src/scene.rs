use crate::range_reader::RangeReader;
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
    let center_x = (area.min_x + area.max_x) / 2.0;
    let center_y = (area.min_y + area.max_y) / 2.0;
    let ground = points.iter().map(|point| point.position[2]).fold(f64::INFINITY, f64::min);
    let column_scale = photo.width() as f64 / (area.max_x - area.min_x);
    let row_scale = photo.height() as f64 / (area.max_y - area.min_y);
    points
        .iter()
        .map(|point| {
            let [x, y, z] = point.position;
            let column = (((x - area.min_x) * column_scale) as u32).min(photo.width() - 1);
            let row = (((area.max_y - y) * row_scale) as u32).min(photo.height() - 1);
            ColoredPoint {
                position: [(x - center_x) as f32, (y - center_y) as f32, (z - ground) as f32],
                color: photo.get_pixel(column, row).0,
            }
        })
        .collect()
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
}
