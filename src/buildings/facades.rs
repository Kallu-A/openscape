use crate::buildings::{Building, Kind, Material};
use image::{Rgb, RgbImage};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

const SMALL_HOUSE_HEIGHT: f64 = 8.0;
const SMALL_HOUSE_SPACING: f64 = 1.4;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Openings {
    Windows,
    Shopfront,
    Entrance,
    Lancets,
    Mansard,
    Zinc,
    HighBand,
    Blind,
}

impl Openings {
    pub fn tile(self) -> (u32, u32) {
        match self {
            Openings::Windows => (4, 4),
            Openings::Entrance | Openings::Mansard | Openings::Shopfront => (4, 1),
            Openings::Lancets => (2, 1),
            _ => (1, 1),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Look {
    pub openings: Openings,
    pub material: Material,
    pub window: u8,
    pub shutters: u8,
    pub railings: bool,
}

impl Look {
    pub fn plain(openings: Openings, material: Material) -> Self {
        Look {
            openings,
            material,
            window: 0,
            shutters: 0,
            railings: false,
        }
    }

    pub fn with_openings(self, openings: Openings) -> Self {
        Look::plain(openings, self.material)
    }
}

pub struct Style {
    pub look: Look,
    pub floor_height: f64,
    pub bay_width: f64,
    pub tint: f64,
    pub shops: bool,
    pub mansard: bool,
}

impl Style {
    pub fn of(building: Option<&Building>) -> Self {
        let Some(building) = building else {
            return Style {
                look: Look::plain(Openings::Windows, Material::Render),
                floor_height: 3.0,
                bay_width: 3.0,
                tint: 1.0,
                shops: false,
                mansard: false,
            };
        };
        let openings = match building.kind {
            Kind::Worship => Openings::Lancets,
            Kind::Monument | Kind::Shed => Openings::Blind,
            Kind::Works => Openings::HighBand,
            Kind::Home | Kind::Shop
                if building.floors.is_some()
                    || building.height.is_none_or(|height| height > 6.0) =>
            {
                Openings::Windows
            }
            Kind::Home | Kind::Shop => Openings::Blind,
        };
        let floor_height = match (openings, building.height, building.floors) {
            (Openings::Lancets, _, _) => 12.0,
            (Openings::HighBand, _, _) => 6.0,
            (_, Some(height), Some(floors)) if floors >= 1.0 => (height / floors).clamp(2.5, 4.5),
            _ => 3.0,
        };
        let stone_built = matches!(building.kind, Kind::Worship | Kind::Monument);
        let material = building.material.unwrap_or(if stone_built {
            Material::Stone
        } else {
            Material::Render
        });
        let shops = openings == Openings::Windows
            && (building.kind == Kind::Shop || building.floors.unwrap_or(0.0) >= 4.0);
        let mansard = openings == Openings::Windows
            && building.floors.unwrap_or(0.0) >= 4.0
            && material != Material::Concrete;

        let mut hasher = DefaultHasher::new();
        if let Some([x, y]) = building.rings.first().and_then(|ring| ring.first()) {
            (x.to_bits(), y.to_bits()).hash(&mut hasher);
        }
        let seed = hasher.finish();
        let pick = |shift: u32, choices: u64| (seed >> shift) % choices;
        let look = if openings == Openings::Windows {
            Look {
                openings,
                material,
                window: pick(0, 3) as u8,
                shutters: pick(8, 5).saturating_sub(1) as u8,
                railings: building.floors.unwrap_or(0.0) >= 4.0 && pick(16, 2) == 0,
            }
        } else {
            Look::plain(openings, material)
        };
        let small_house = building.floors.is_some_and(|floors| floors <= 2.0)
            || building.height.is_some_and(|height| height <= SMALL_HOUSE_HEIGHT);
        let spacing = if small_house { SMALL_HOUSE_SPACING } else { 1.0 };
        Style {
            look,
            floor_height,
            bay_width: [3.0, 3.5, 4.0][pick(24, 3) as usize] * spacing,
            tint: 0.92 + 0.16 * pick(32, 100) as f64 / 100.0,
            shops,
            mansard,
        }
    }
}

impl Material {
    pub fn color(self) -> Option<[f64; 3]> {
        match self {
            Material::Brick => Some([165.0, 95.0, 75.0]),
            Material::Stone => Some([200.0, 190.0, 170.0]),
            Material::Concrete => Some([170.0, 170.0, 165.0]),
            Material::Wood => Some([140.0, 105.0, 75.0]),
            Material::Render => None,
        }
    }
}

pub fn texture(look: Look, night: bool) -> RgbImage {
    let (bays, floors) = look.openings.tile();
    RgbImage::from_fn(64 * bays, 64 * floors, |x, y| {
        let (column, row, bay, floor) = (x % 64, y % 64, x / 64, y / 64);
        let (color, glass) = opening_color(look, column, row, bay);
        let material = if glass {
            1.0
        } else {
            material_shade(look.material, column, row)
        };
        let color = match (night, glass) {
            (false, _) => color,
            (true, true) if lit(look.openings, bay, floor) => match look.openings {
                Openings::Lancets => [0.8, 0.62, 0.4],
                Openings::Shopfront => [0.85, 0.7, 0.48],
                _ => [0.95, 0.78, 0.5],
            },
            (true, true) => color.map(|channel| channel * 0.45),
            (true, false) => color.map(|channel| channel * 0.42),
        };
        Rgb(color.map(|channel| (255.0 * channel * material).round().clamp(0.0, 255.0) as u8))
    })
}

fn lit(openings: Openings, bay: u32, floor: u32) -> bool {
    match openings {
        Openings::Lancets => true,
        Openings::Shopfront => bay != 2,
        _ => (bay.wrapping_mul(73_856_093) ^ floor.wrapping_mul(19_349_663)) % 5 < 2,
    }
}

fn material_shade(material: Material, column: u32, row: u32) -> f64 {
    let joint = match material {
        Material::Brick => row.is_multiple_of(4) || (column + (row / 4 % 2) * 4).is_multiple_of(8),
        Material::Stone => row.is_multiple_of(10) || (column + (row / 10 % 2) * 8).is_multiple_of(16),
        Material::Concrete => row.is_multiple_of(32) || column.is_multiple_of(32),
        Material::Wood => column.is_multiple_of(6),
        Material::Render => false,
    };
    if joint { 0.84 } else { 1.0 }
}

const SHUTTER_COLORS: [[f64; 3]; 3] = [[0.42, 0.58, 0.48], [0.45, 0.52, 0.64], [0.93, 0.92, 0.88]];

fn gray(shade: f64) -> [f64; 3] {
    [shade; 3]
}

fn window(look: Look, column: u32, row: u32) -> Option<([f64; 3], bool)> {
    let (left, right, top) = match look.window {
        0 => (23, 41, 14),
        1 => (22, 42, 12),
        _ => (20, 44, 8),
    };
    let bottom = 46;
    let glass = (left..right).contains(&column) && (top..bottom).contains(&row);
    let frame = (left - 2..right + 2).contains(&column) && (top - 2..bottom + 2).contains(&row);
    let sill = (left - 4..right + 4).contains(&column) && (bottom + 2..bottom + 5).contains(&row);
    let railing = look.railings
        && (left..right).contains(&column)
        && (bottom - 9..bottom).contains(&row)
        && (row == bottom - 9 || column.is_multiple_of(3));
    let shutter = look.shutters > 0
        && ((left - 10..left - 2).contains(&column) || (right + 2..right + 10).contains(&column))
        && (top - 2..bottom + 2).contains(&row);
    if railing {
        Some((gray(0.12), false))
    } else if glass {
        Some((gray(0.2), true))
    } else if frame || sill {
        Some((gray(1.0), false))
    } else if shutter {
        let slat = if row.is_multiple_of(3) { 0.85 } else { 1.0 };
        Some((
            SHUTTER_COLORS[look.shutters as usize - 1].map(|channel| channel * slat),
            false,
        ))
    } else {
        None
    }
}

fn door(column: u32, row: u32) -> Option<([f64; 3], bool)> {
    let arch = |inset: f64| {
        let offset = column as f64 - 31.5;
        let half = 20.0 - inset;
        let spring = 24.0;
        offset.abs() < half && (row as f64 >= spring || (spring - row as f64).hypot(offset) < half)
    };
    if arch(2.0) {
        Some((gray(if column.is_multiple_of(10) { 0.18 } else { 0.26 }), false))
    } else if arch(0.0) {
        Some((gray(1.0), false))
    } else {
        None
    }
}

fn opening_color(look: Look, column: u32, row: u32, bay: u32) -> ([f64; 3], bool) {
    let wall = (gray(0.86), false);
    match look.openings {
        Openings::Windows => window(look, column, row).unwrap_or(wall),
        Openings::Entrance if bay == 1 => door(column, row).unwrap_or(wall),
        Openings::Entrance => window(
            Look {
                railings: false,
                ..look
            },
            column,
            row,
        )
        .unwrap_or(wall),
        Openings::Shopfront => {
            let glass = (4..60).contains(&column) && (12..60).contains(&row);
            if row < 8 {
                (gray(0.55), false)
            } else if glass && (30..34).contains(&column) {
                (gray(0.5), false)
            } else if glass {
                (gray(0.18), true)
            } else if row >= 60 {
                (gray(0.7), false)
            } else {
                wall
            }
        }
        Openings::Lancets => {
            let offset = (column as f64 - 31.5).abs();
            let half_width = |row: u32| {
                if row >= 22 {
                    7.0
                } else if row >= 6 {
                    7.0 * ((row - 6) as f64 / 16.0).sqrt()
                } else {
                    0.0
                }
            };
            if row < 58 && offset < half_width(row) {
                (gray(0.22), true)
            } else if row < 60 && offset < half_width(row.saturating_sub(2)) + 2.0 && row >= 4 {
                (gray(1.0), false)
            } else {
                (gray(0.9), false)
            }
        }
        Openings::Mansard | Openings::Zinc => {
            let offset = (column as f64 - 31.5).abs();
            let dormer = look.openings == Openings::Mansard && bay.is_multiple_of(2);
            if dormer && (25..39).contains(&column) && (22..56).contains(&row) {
                (gray(0.2), true)
            } else if dormer && (22..42).contains(&column) && (16..58).contains(&row) {
                (gray(1.0), false)
            } else if dormer && (6..16).contains(&row) && offset < (row - 6) as f64 * 1.1 {
                (gray(0.75), false)
            } else {
                (gray(if column.is_multiple_of(8) { 0.8 } else { 1.0 }), false)
            }
        }
        Openings::HighBand => {
            if (8..20).contains(&row) && !column.is_multiple_of(16) {
                (gray(0.35), true)
            } else {
                (gray(1.0), false)
            }
        }
        Openings::Blind => (gray(1.0), false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_of_flats_gets_windows_one_row_per_floor_and_a_church_gets_tall_stone_lancets() {
        let flats = Building {
            kind: Kind::Home,
            floors: Some(5.0),
            height: Some(16.0),
            material: Some(Material::Brick),
            ..Building::default()
        };
        let church = Building {
            kind: Kind::Worship,
            height: Some(30.0),
            ..Building::default()
        };
        let shed = Building {
            kind: Kind::Shed,
            height: Some(3.0),
            ..Building::default()
        };

        let flats = Style::of(Some(&flats));
        let church = Style::of(Some(&church));

        assert_eq!(
            (flats.look.openings, flats.look.material),
            (Openings::Windows, Material::Brick)
        );
        assert_eq!(flats.floor_height, 3.2);
        assert_eq!(
            (church.look.openings, church.look.material),
            (Openings::Lancets, Material::Stone)
        );
        assert!(church.floor_height > 10.0);
        assert_eq!(Style::of(Some(&shed)).look.openings, Openings::Blind);
    }

    #[test]
    fn a_building_bd_topo_says_nothing_about_gets_windows_rather_than_a_blind_wall() {
        assert_eq!(
            Style::of(Some(&Building::default())).look.openings,
            Openings::Windows
        );
        assert_eq!(Style::of(None).look.openings, Openings::Windows);
    }

    #[test]
    fn a_city_block_or_a_shop_gets_shopfronts_on_its_ground_floor_but_a_house_does_not() {
        let block = Building {
            kind: Kind::Home,
            floors: Some(5.0),
            ..Building::default()
        };
        let shop = Building {
            kind: Kind::Shop,
            floors: Some(2.0),
            ..Building::default()
        };
        let house = Building {
            kind: Kind::Home,
            floors: Some(2.0),
            ..Building::default()
        };

        assert!(Style::of(Some(&block)).shops);
        assert!(Style::of(Some(&shop)).shops);
        assert!(!Style::of(Some(&house)).shops);
    }

    #[test]
    fn at_night_some_windows_glow_and_the_rest_of_the_facade_goes_dark() {
        let look = Look::plain(Openings::Windows, Material::Render);

        let day = texture(look, false);
        let night = texture(look, true);

        let glass = day.pixels().filter(|pixel| pixel.0[0] < 60).count();
        let glowing = night
            .pixels()
            .filter(|pixel| pixel.0[0] > 200 && pixel.0[2] < 150)
            .count();
        assert!(glowing > 0 && glowing < glass);
        assert!(night.get_pixel(2, 2).0[0] < day.get_pixel(2, 2).0[0] / 2);
    }

    #[test]
    fn a_small_house_has_its_windows_further_apart_than_a_block_of_flats() {
        let house = Building {
            rings: vec![vec![[0.0, 0.0]]],
            floors: Some(2.0),
            height: Some(7.0),
            ..Building::default()
        };
        let flats = Building {
            floors: Some(5.0),
            height: Some(16.0),
            ..house.clone()
        };

        let (house, flats) = (Style::of(Some(&house)), Style::of(Some(&flats)));

        assert_eq!(house.look.openings, Openings::Windows);
        assert!(house.bay_width > 4.19);
        assert!((house.bay_width / flats.bay_width - SMALL_HOUSE_SPACING).abs() < 1e-9);
    }

    #[test]
    fn neighboring_blocks_of_flats_do_not_all_look_the_same() {
        let looks: Vec<(Look, u64, u64)> = (0..12)
            .map(|index| {
                let corner = [index as f64 * 15.0, 0.0];
                let block = Building {
                    rings: vec![vec![corner]],
                    floors: Some(5.0),
                    ..Building::default()
                };
                let style = Style::of(Some(&block));
                (
                    style.look,
                    (style.bay_width * 10.0) as u64,
                    (style.tint * 100.0) as u64,
                )
            })
            .collect();

        let first = looks[0];
        assert!(looks.iter().any(|&look| look != first));
        assert!(
            looks
                .iter()
                .all(|(look, _, _)| look.openings == Openings::Windows)
        );
    }
}
