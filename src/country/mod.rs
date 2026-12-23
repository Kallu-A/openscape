mod belgian_grid;
mod belgium;
mod dutch_grid;
mod elevation;
mod france;
mod netherlands;
mod osm;
mod poland;
mod polish_grid;
mod swiss_grid;
mod switzerland;
#[cfg(test)]
pub mod testland;
mod wms;

use crate::building::Building;
use crate::geometry::Ring;
use crate::grid::Grid;
use crate::scene::{Area, LidarPoint};
use image::RgbImage;

pub struct Place {
    pub label: String,
    pub x: f64,
    pub y: f64,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cover {
    Trees,
    Conifers,
    Open,
}

pub struct Vegetation {
    pub cover: Cover,
    pub rings: Vec<Ring>,
}

pub struct Street {
    pub name: String,
    pub line: Vec<[f64; 2]>,
    pub width: Option<f64>,
}

pub struct Railway {
    pub nature: String,
    pub line: Vec<[f64; 2]>,
}

#[derive(Clone, Copy)]
pub struct Sale {
    pub position: [f64; 2],
    pub price_per_square_meter: f64,
    pub year: u32,
}

pub struct Record {
    pub outline: Vec<Ring>,
    pub facts: Facts,
}

#[derive(Clone, Default)]
pub struct Facts {
    pub built: Option<u32>,
    pub energy: Option<char>,
    pub walls: Option<String>,
    pub roof: Option<String>,
}

pub trait Country: Sync {
    fn code(&self) -> &'static str;
    fn coordinates(&self) -> &'static str;
    fn credit(&self) -> &'static str;
    fn locate(&self, address: &str) -> crate::Result<Place>;
    fn lidar(&self, area: &Area) -> crate::Result<Vec<LidarPoint>>;
    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage>;
    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid>;
    fn buildings(&self, area: &Area) -> crate::Result<Vec<Building>>;
    fn water(&self, area: &Area) -> crate::Result<Vec<Vec<Ring>>>;
    fn vegetation(&self, area: &Area) -> crate::Result<Vec<Vegetation>>;
    fn streets(&self, area: &Area) -> crate::Result<Vec<Street>>;
    fn railways(&self, area: &Area) -> crate::Result<Vec<Railway>>;
    fn sales(&self, _area: &Area) -> crate::Result<Vec<Sale>> {
        Ok(Vec::new())
    }
    fn old_photos(&self, _area: &Area, _meters_per_pixel: f64) -> crate::Result<Vec<(String, RgbImage)>> {
        Ok(Vec::new())
    }
    fn records(&self, _area: &Area) -> crate::Result<Vec<Record>> {
        Ok(Vec::new())
    }
}

pub fn named(name: &str) -> crate::Result<Box<dyn Country>> {
    match name.to_lowercase().as_str() {
        "fr" | "france" => Ok(Box::new(france::France)),
        "ch" | "switzerland" | "suisse" | "schweiz" | "svizzera" => {
            Ok(Box::new(switzerland::Switzerland))
        }
        "be" | "belgium" | "belgique" | "belgie" | "belgië" => Ok(Box::new(belgium::Belgium)),
        "nl" | "netherlands" | "nederland" | "pays-bas" => Ok(Box::new(netherlands::Netherlands)),
        "pl" | "poland" | "polska" | "pologne" => Ok(Box::new(poland::Poland)),
        other => Err(format!(
            "no data sources for the country \"{other}\" yet, only fr (France), ch (Switzerland), be (Belgium), nl (Netherlands) and pl (Poland)"
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_country_is_found_by_its_code_or_name_and_an_unknown_one_is_refused() {
        assert_eq!(named("FR").unwrap().code(), "fr");
        assert_eq!(named("France").unwrap().code(), "fr");
        assert_eq!(named("Suisse").unwrap().code(), "ch");
        assert_eq!(named("België").unwrap().code(), "be");
        assert_eq!(named("Nederland").unwrap().code(), "nl");
        assert_eq!(named("Polska").unwrap().code(), "pl");
        assert!(named("atlantis").is_err());
    }
}
