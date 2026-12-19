use crate::geoplateforme::Building;
use image::{Rgb, RgbImage};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Openings {
    Windows,
    Shopfront,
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
}

pub struct Style {
    pub look: Look,
    pub floor_height: f64,
    pub shops: bool,
}

impl Style {
    pub fn of(building: Option<&Building>) -> Self {
        let Some(building) = building else {
            return Style {
                look: Look { openings: Openings::Windows, material: Material::Render },
                floor_height: 3.0,
                shops: false,
            };
        };
        let monument = building.usage == "Religieux"
            || matches!(
                building.nature.as_str(),
                "Eglise" | "Chapelle" | "Tour, donjon" | "Château" | "Arc de triomphe" | "Monument" | "Fort, blockhaus, casemate"
            );
        let shed = building.light || building.usage == "Annexe";
        let works = building.nature == "Industriel, agricole ou commercial"
            || matches!(building.usage.as_str(), "Industriel" | "Agricole" | "Sportif");
        let openings = if monument || shed {
            Openings::Blind
        } else if works {
            Openings::HighBand
        } else if building.floors.is_some() || building.height.is_none_or(|height| height > 6.0) {
            Openings::Windows
        } else {
            Openings::Blind
        };
        let floor_height = match (openings, building.height, building.floors) {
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
        Style { look: Look { openings, material }, floor_height, shops }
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
        let shade = material_shade(look.material, column, row) * opening_shade(look.openings, column, row);
        Rgb([(255.0 * shade).round() as u8; 3])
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

fn opening_shade(openings: Openings, column: u32, row: u32) -> f64 {
    match openings {
        Openings::Windows => {
            let glass = (22..42).contains(&column) && (14..46).contains(&row);
            let frame = (20..44).contains(&column) && (12..48).contains(&row);
            let sill = (18..46).contains(&column) && (48..51).contains(&row);
            if glass {
                0.2
            } else if frame || sill {
                1.0
            } else {
                0.86
            }
        }
        Openings::Shopfront => {
            let sign = row < 8;
            let mullion = (30..34).contains(&column);
            let glass = (4..60).contains(&column) && (12..60).contains(&row);
            if sign {
                0.55
            } else if glass && mullion {
                0.5
            } else if glass {
                0.18
            } else if row >= 60 {
                0.7
            } else {
                0.86
            }
        }
        Openings::HighBand => {
            if (8..20).contains(&row) && column % 16 != 0 {
                0.35
            } else {
                1.0
            }
        }
        Openings::Blind => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_of_flats_gets_windows_one_row_per_floor_and_a_church_stays_blind_stone() {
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

        assert_eq!(flats.look, Look { openings: Openings::Windows, material: Material::Brick });
        assert_eq!(flats.floor_height, 3.2);
        assert_eq!(Style::of(Some(&church)).look, Look { openings: Openings::Blind, material: Material::Stone });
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
}
