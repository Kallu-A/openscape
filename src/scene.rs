use crate::grid::Grid;
use crate::photo::{photo_color, sunlight};
use crate::range_reader::RangeReader;
use crate::relief::Relief;
use copc_rs::{Bounds, BoundsSelection, CopcReader, LodSelection, Vector};
use image::RgbImage;
use rayon::prelude::*;

pub struct Area {
    pub min_x: f64,
    pub min_y: f64,
    pub max_x: f64,
    pub max_y: f64,
}

impl Area {
    pub const EVERYWHERE: Area = Area {
        min_x: f64::NEG_INFINITY,
        min_y: f64::NEG_INFINITY,
        max_x: f64::INFINITY,
        max_y: f64::INFINITY,
    };

    pub fn around(x: f64, y: f64, radius: f64) -> Self {
        Self {
            min_x: x - radius,
            min_y: y - radius,
            max_x: x + radius,
            max_y: y + radius,
        }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        (self.min_x..self.max_x).contains(&x) && (self.min_y..self.max_y).contains(&y)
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

pub fn read_points(url: &str, area: &Area) -> crate::Result<Vec<LidarPoint>> {
    let mut reader = CopcReader::new(RangeReader::open(url)?)?;
    let tile = reader.header().bounds();
    let bounds = Bounds {
        min: Vector {
            x: area.min_x,
            y: area.min_y,
            z: tile.min.z,
        },
        max: Vector {
            x: area.max_x,
            y: area.max_y,
            z: tile.max.z,
        },
    };
    let mut points = Vec::new();
    for point in reader.points(LodSelection::All, BoundsSelection::Within(bounds))? {
        let point = point?;
        let class = u8::from(point.classification);
        if matches!(class, 7 | 18 | 65 | 66) {
            continue;
        }
        points.push(LidarPoint {
            position: [point.x, point.y, point.z],
            class,
        });
    }
    Ok(points)
}

pub fn colorize(
    points: &[LidarPoint],
    photo: &RgbImage,
    area: &Area,
    relief: &Relief,
    origin: [f64; 3],
) -> Vec<ColoredPoint> {
    points
        .par_iter()
        .map(|point| {
            let [x, y, z] = point.position;
            let (color, normal) = if relief.seen_on_photo(point.position, 0.5) {
                let [photo_x, photo_y] = relief.on_photo(point.position);
                (
                    photo_color(photo, area, photo_x, photo_y),
                    surface_normal(&relief.top, x, y),
                )
            } else {
                let facing = outward(&relief.top, x, y);
                let light = sunlight(facing);
                let color = relief
                    .hidden_color(point.class, x, y)
                    .map(|channel| (channel * light).min(255.0).round() as u8);
                (
                    color,
                    facing.map_or([0.0, 0.0, 1.0], |[east, north]| {
                        [east as f32, north as f32, 0.0]
                    }),
                )
            };
            ColoredPoint {
                position: [
                    (x - origin[0]) as f32,
                    (y - origin[1]) as f32,
                    (z - origin[2]) as f32,
                ],
                normal,
                color,
            }
        })
        .collect()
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
        [
            (-slope_east / length) as f32,
            (-slope_north / length) as f32,
            (1.0 / length) as f32,
        ]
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

        let points = [LidarPoint {
            position: [1005.5, 2005.5, 150.0],
            class: 2,
        }];

        let scene = colorize(
            &points,
            &photo,
            &area,
            &Relief::measure(&points, &photo, &[], &area),
            [1000.0, 2000.0, 150.0],
        );

        assert_eq!(scene[0].color, [200, 80, 40]);
    }

    #[test]
    fn points_are_placed_around_the_origin_of_the_scene() {
        let area = Area::around(1000.0, 2000.0, 10.0);
        let photo = RgbImage::new(4, 4);
        let points = [
            LidarPoint {
                position: [1002.0, 1997.0, 150.0],
                class: 6,
            },
            LidarPoint {
                position: [1000.0, 2000.0, 140.0],
                class: 2,
            },
        ];

        let scene = colorize(
            &points,
            &photo,
            &area,
            &Relief::measure(&points, &photo, &[], &area),
            [1000.0, 2000.0, 140.0],
        );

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
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        points.push(LidarPoint {
            position: [-0.1, 0.1, 4.0],
            class: 6,
        });

        let scene = colorize(
            &points,
            &photo,
            &area,
            &Relief::measure(&points, &photo, &[], &area),
            [0.0, 0.0, 0.0],
        );

        assert_eq!(scene[0].color, [255, 0, 0]);
        assert_ne!(scene[points.len() - 1].color, [255, 0, 0]);
    }
}
