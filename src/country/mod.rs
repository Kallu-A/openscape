mod france;
mod osm;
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

pub trait Country: Sync {
    fn code(&self) -> &'static str;
    fn coordinates(&self) -> &'static str;
    fn project(&self, latitude: f64, longitude: f64) -> [f64; 2];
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
}

pub fn named(name: &str) -> crate::Result<Box<dyn Country>> {
    match name.to_lowercase().as_str() {
        "fr" | "france" => Ok(Box::new(france::France)),
        "ch" | "switzerland" | "suisse" | "schweiz" | "svizzera" => {
            Ok(Box::new(switzerland::Switzerland))
        }
        other => Err(format!(
            "no data sources for the country \"{other}\" yet, only fr (France) and ch (Switzerland)"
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
        assert!(named("atlantis").is_err());
    }
}
