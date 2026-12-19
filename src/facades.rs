use crate::geoplateforme::Building;
use image::{Rgb, RgbImage};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Openings {
    Windows,
    Shopfront,
    Lancets,
    HighBand,
    Blind,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Material {
    Brick,
    Stone,
    Concrete,
    Wood,
    Render,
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
        Look { openings, material, window: 0, shutters: 0, railings: false }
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
            };
        };
        let worship = building.usage == "Religieux" || matches!(building.nature.as_str(), "Eglise" | "Chapelle");
        let monument = worship
            || matches!(
                building.nature.as_str(),
                "Tour, donjon" | "Château" | "Arc de triomphe" | "Monument" | "Fort, blockhaus, casemate"
            );
        let shed = building.light || building.usage == "Annexe";
        let works = building.nature == "Industriel, agricole ou commercial"
            || matches!(building.usage.as_str(), "Industriel" | "Agricole" | "Sportif");
        let openings = if worship {
            Openings::Lancets
        } else if monument || shed {
            Openings::Blind
        } else if works {
            Openings::HighBand
        } else if building.floors.is_some() || building.height.is_none_or(|height| height > 6.0) {
            Openings::Windows
        } else {
            Openings::Blind
        };
        let floor_height = match (openings, building.height, building.floors) {
            (Openings::Lancets, _, _) => 12.0,
            (Openings::HighBand, _, _) => 6.0,
            (_, Some(height), Some(floors)) if floors >= 1.0 => (height / floors).clamp(2.5, 4.5),
            _ => 3.0,
        };
        let material = match building.wall_material {
            Some(1 | 2) => Material::Stone,
            Some(3 | 5) => Material::Concrete,
            Some(4) => Material::Brick,
            Some(6) => Material::Wood,
            _ if monument => Material::Stone,
            _ => Material::Render,
        };
        let shops = openings == Openings::Windows
            && (building.usage == "Commercial et services" || building.floors.unwrap_or(0.0) >= 4.0);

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
        Style {
            look,
            floor_height,
            bay_width: [2.6, 3.0, 3.4][pick(24, 3) as usize],
            tint: 0.92 + 0.16 * pick(32, 100) as f64 / 100.0,
            shops,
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

pub fn texture(look: Look) -> RgbImage {
    RgbImage::from_fn(64, 64, |column, row| {
        let material = material_shade(look.material, column, row);
        Rgb(opening_color(look, column, row).map(|channel| (255.0 * channel * material).round() as u8))
    })
}

fn material_shade(material: Material, column: u32, row: u32) -> f64 {
    let joint = match material {
        Material::Brick => row % 4 == 0 || (column + (row / 4 % 2) * 4) % 8 == 0,
        Material::Stone => row % 10 == 0 || (column + (row / 10 % 2) * 8) % 16 == 0,
        Material::Concrete => row % 32 == 0 || column % 32 == 0,
        Material::Wood => column % 6 == 0,
        Material::Render => false,
    };
    if joint { 0.84 } else { 1.0 }
}

const SHUTTER_COLORS: [[f64; 3]; 3] = [[0.42, 0.58, 0.48], [0.45, 0.52, 0.64], [0.93, 0.92, 0.88]];

fn opening_color(look: Look, column: u32, row: u32) -> [f64; 3] {
    let gray = |shade: f64| [shade; 3];
    match look.openings {
        Openings::Windows => {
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
                && (row == bottom - 9 || column % 3 == 0);
            let shutter = look.shutters > 0
                && ((left - 10..left - 2).contains(&column) || (right + 2..right + 10).contains(&column))
                && (top - 2..bottom + 2).contains(&row);
            if railing {
                gray(0.12)
            } else if glass {
                gray(0.2)
            } else if frame || sill {
                gray(1.0)
            } else if shutter {
                let slat = if row % 3 == 0 { 0.85 } else { 1.0 };
                SHUTTER_COLORS[look.shutters as usize - 1].map(|channel| channel * slat)
            } else {
                gray(0.86)
            }
        }
        Openings::Shopfront => {
            let sign = row < 8;
            let mullion = (30..34).contains(&column);
            let glass = (4..60).contains(&column) && (12..60).contains(&row);
            gray(if sign {
                0.55
            } else if glass && mullion {
                0.5
            } else if glass {
                0.18
            } else if row >= 60 {
                0.7
            } else {
                0.86
            })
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
            let glass = row < 58 && offset < half_width(row);
            let frame = row < 60 && offset < half_width(row.saturating_sub(2)) + 2.0 && row >= 4;
            gray(if glass {
                0.22
            } else if frame {
                1.0
            } else {
                0.9
            })
        }
        Openings::HighBand => gray(if (8..20).contains(&row) && column % 16 != 0 { 0.35 } else { 1.0 }),
        Openings::Blind => gray(1.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_of_flats_gets_windows_one_row_per_floor_and_a_church_gets_tall_stone_lancets() {
        let flats = Building {
            usage: "Résidentiel".to_string(),
            floors: Some(5.0),
            height: Some(16.0),
            wall_material: Some(4),
            ..Building::default()
        };
        let church = Building { nature: "Eglise".to_string(), height: Some(30.0), ..Building::default() };
        let shed = Building { light: true, height: Some(3.0), ..Building::default() };

        let flats = Style::of(Some(&flats));
        let church = Style::of(Some(&church));

        assert_eq!((flats.look.openings, flats.look.material), (Openings::Windows, Material::Brick));
        assert_eq!(flats.floor_height, 3.2);
        assert_eq!((church.look.openings, church.look.material), (Openings::Lancets, Material::Stone));
        assert!(church.floor_height > 10.0);
        assert_eq!(Style::of(Some(&shed)).look.openings, Openings::Blind);
    }

    #[test]
    fn a_building_bd_topo_says_nothing_about_gets_windows_rather_than_a_blind_wall() {
        assert_eq!(Style::of(Some(&Building::default())).look.openings, Openings::Windows);
        assert_eq!(Style::of(None).look.openings, Openings::Windows);
    }

    #[test]
    fn a_city_block_or_a_shop_gets_shopfronts_on_its_ground_floor_but_a_house_does_not() {
        let block = Building { usage: "Résidentiel".to_string(), floors: Some(5.0), ..Building::default() };
        let shop = Building { usage: "Commercial et services".to_string(), floors: Some(2.0), ..Building::default() };
        let house = Building { usage: "Résidentiel".to_string(), floors: Some(2.0), ..Building::default() };

        assert!(Style::of(Some(&block)).shops);
        assert!(Style::of(Some(&shop)).shops);
        assert!(!Style::of(Some(&house)).shops);
    }

    #[test]
    fn neighboring_blocks_of_flats_do_not_all_look_the_same() {
        let looks: Vec<(Look, u64, u64)> = (0..12)
            .map(|index| {
                let corner = [index as f64 * 15.0, 0.0];
                let block = Building { rings: vec![vec![corner]], floors: Some(5.0), ..Building::default() };
                let style = Style::of(Some(&block));
                (style.look, (style.bay_width * 10.0) as u64, (style.tint * 100.0) as u64)
            })
            .collect();

        let first = looks[0];
        assert!(looks.iter().any(|&look| look != first));
        assert!(looks.iter().all(|(look, _, _)| look.openings == Openings::Windows));
    }
}
