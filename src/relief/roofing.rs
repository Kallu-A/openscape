use crate::geo::area::Area;
use crate::photo::photo_color;
use crate::relief::{Relief, median};
use image::{Rgb, RgbImage};

const MIN_SAMPLES: usize = 20;
const PITCHED_SLOPE: f64 = 0.2;
const TEXTURE_SIDE: u32 = 128;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Roofing {
    Tiles,
    Slate,
    Zinc,
    Flat,
    Green,
}

impl Roofing {
    pub fn name(self) -> &'static str {
        match self {
            Roofing::Tiles => "clay tiles",
            Roofing::Slate => "slate",
            Roofing::Zinc => "zinc or metal",
            Roofing::Flat => "flat roof",
            Roofing::Green => "green roof",
        }
    }

    fn of([red, green, blue]: [f64; 3], pitched_share: f64) -> Self {
        if green > red + 20.0 && green > blue + 15.0 {
            Roofing::Green
        } else if pitched_share < 0.3 {
            Roofing::Flat
        } else if red > blue + 30.0 && red > green + 10.0 {
            Roofing::Tiles
        } else if (red + green + blue) / 3.0 < 95.0 {
            Roofing::Slate
        } else {
            Roofing::Zinc
        }
    }
}

pub fn measure(
    relief: &Relief,
    photo: &RgbImage,
    area: &Area,
    count: usize,
) -> Vec<Option<(Roofing, [f64; 3])>> {
    let step = relief.surface.cell_size();
    let mut colors = vec![Vec::new(); count];
    let mut pitched = vec![0usize; count];
    for (x, y) in relief.buildings.cell_centers() {
        let building = relief.buildings.at(x, y);
        let height = relief.surface.at(x, y);
        if building.is_nan() || height.is_nan() || building as usize >= count {
            continue;
        }
        let slope_east = (relief.surface.at(x + step, y) - relief.surface.at(x - step, y)) / (2.0 * step);
        let slope_north = (relief.surface.at(x, y + step) - relief.surface.at(x, y - step)) / (2.0 * step);
        let slope = slope_east.hypot(slope_north);
        if slope > 1.5 {
            continue;
        }
        let building = building as usize;
        if slope > PITCHED_SLOPE {
            pitched[building] += 1;
        }
        let [photo_x, photo_y] = relief.on_photo([x, y, height]);
        colors[building].push(photo_color(photo, area, photo_x, photo_y));
    }
    colors
        .iter()
        .zip(pitched)
        .map(|(samples, pitched)| {
            (samples.len() >= MIN_SAMPLES).then(|| {
                let color = median(samples);
                (Roofing::of(color, pitched as f64 / samples.len() as f64), color)
            })
        })
        .collect()
}

pub fn texture(roofing: Roofing) -> RgbImage {
    let side = TEXTURE_SIDE;
    RgbImage::from_fn(side, side, |x, y| {
        let grain = 0.94 + 0.06 * noise(x, y);
        let shade = match roofing {
            Roofing::Tiles => {
                let (row, within) = (y / 21, y % 21);
                let offset = if row.is_multiple_of(2) { 0 } else { 8 };
                let joint = (x + offset).is_multiple_of(16);
                let curve = 0.86 + 0.14 * (std::f64::consts::PI * ((x + offset) % 16) as f64 / 16.0).sin();
                if within >= 18 {
                    0.62
                } else if joint {
                    0.75
                } else {
                    curve
                }
            }
            Roofing::Slate => {
                let (row, within) = (y / 16, y % 16);
                let offset = if row.is_multiple_of(2) { 0 } else { 10 };
                if within >= 14 || (x + offset).is_multiple_of(21) {
                    0.7
                } else {
                    0.92 + 0.08 * noise(x / 21 + row * 7, row)
                }
            }
            Roofing::Zinc => match x % 32 {
                0 => 1.12,
                1 => 0.78,
                _ => 0.96,
            },
            Roofing::Flat => {
                if x.is_multiple_of(64) || y.is_multiple_of(64) {
                    0.85
                } else {
                    0.9 + 0.12 * noise(x, y)
                }
            }
            Roofing::Green => 0.8 + 0.3 * noise(x / 3, y / 3),
        };
        let level = (255.0 * shade * grain).round().clamp(0.0, 255.0) as u8;
        Rgb([level; 3])
    })
}

fn noise(x: u32, y: u32) -> f64 {
    let mixed = (x.wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77)).wrapping_mul(0xC2B2_AE3D);
    (mixed >> 8) as f64 / (1u32 << 24) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_roof_is_read_as_tiles_slate_zinc_flat_or_green_from_its_color_and_slope() {
        assert_eq!(Roofing::of([170.0, 95.0, 75.0], 0.9), Roofing::Tiles);
        assert_eq!(Roofing::of([70.0, 72.0, 80.0], 0.9), Roofing::Slate);
        assert_eq!(Roofing::of([150.0, 152.0, 158.0], 0.9), Roofing::Zinc);
        assert_eq!(Roofing::of([170.0, 95.0, 75.0], 0.1), Roofing::Flat);
        assert_eq!(Roofing::of([90.0, 120.0, 70.0], 0.1), Roofing::Green);
    }

    #[test]
    fn every_roof_covering_has_its_own_pattern() {
        let textures: Vec<RgbImage> = [
            Roofing::Tiles,
            Roofing::Slate,
            Roofing::Zinc,
            Roofing::Flat,
            Roofing::Green,
        ]
        .map(texture)
        .into_iter()
        .collect();

        for (index, texture) in textures.iter().enumerate() {
            assert_eq!(texture.dimensions(), (TEXTURE_SIDE, TEXTURE_SIDE));
            assert!(textures[index + 1..].iter().all(|other| other != texture));
        }
    }
}
