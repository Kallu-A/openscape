mod grid;

use grid::{to_lambert72, to_wgs84};
use super::shared::elevation::{self, Coverage};
use super::shared::osm::{self, Degrees};
use super::shared::wms::Service;
use super::{Country, Place, Railway, Street, Vegetation};
use crate::buildings::Building;
use crate::geo::area::Area;
use crate::geo::geometry::Ring;
use crate::geo::grid::Grid;
use crate::lidar::LidarPoint;
use crate::net::http::get;
use image::RgbImage;
use serde_json::Value;

const GEOLOCATION: &str = "https://geo.api.vlaanderen.be/geolocation/v4/Location";
const SURFACE: Coverage = Coverage {
    url: "https://geo.api.vlaanderen.be/DHMV/wcs",
    name: "DHMVII_DSM_1m",
    crs: "EPSG:31370",
    format: "GeoTIFF",
};
const TERRAIN: Coverage = Coverage {
    name: "DHMVII_DTM_1m",
    ..SURFACE
};
const ELEVATION_CELL: f64 = 1.0;
const PHOTO: Service = Service {
    url: "https://geo.api.vlaanderen.be/OMWRGBMRVL/wms",
    crs: "EPSG:31370",
    max_side: 2000,
    north_first: false,
};
const MARGIN_DEGREES: f64 = 0.0005;

pub struct Belgium;

pub fn country() -> Box<dyn Country> {
    Box::new(Belgium)
}

impl Country for Belgium {
    fn code(&self) -> &'static str {
        "be"
    }

    fn name(&self) -> &'static str {
        "Belgium"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["belgium", "belgique", "belgie", "belgië"]
    }

    fn time_zone(&self) -> &'static str {
        "Europe/Brussels"
    }

    fn coordinates(&self) -> &'static str {
        "Belgian Lambert 72 (EPSG:31370)"
    }

    fn credit(&self) -> &'static str {
        "Digitaal Vlaanderen DHMV II and orthophotos; OpenStreetMap contributors, ODbL"
    }

    fn locate(&self, address: &str) -> crate::Result<Place> {
        let body: Value = serde_json::from_slice(&get(GEOLOCATION, &[("q", address), ("c", "1")])?)?;
        place_from(&body, address)
    }

    fn lidar(&self, area: &Area) -> crate::Result<Vec<LidarPoint>> {
        let surface = elevation::read(&SURFACE, area, ELEVATION_CELL)?;
        let terrain = elevation::read(&TERRAIN, area, ELEVATION_CELL)?;
        let buildings = self.buildings(area).unwrap_or_default();
        Ok(elevation::points_from(&surface, &terrain, &buildings))
    }

    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        PHOTO.photo("Ortho", area, meters_per_pixel)
    }

    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid> {
        let mut terrain = elevation::read(&TERRAIN, area, cell)?;
        terrain.fill_holes(0.0);
        Ok(terrain)
    }

    fn buildings(&self, area: &Area) -> crate::Result<Vec<Building>> {
        osm::buildings(&degrees(area), &to_lambert72)
    }

    fn water(&self, area: &Area) -> crate::Result<Vec<Vec<Ring>>> {
        osm::water(&degrees(area), &to_lambert72)
    }

    fn vegetation(&self, area: &Area) -> crate::Result<Vec<Vegetation>> {
        osm::vegetation(&degrees(area), &to_lambert72)
    }

    fn streets(&self, area: &Area) -> crate::Result<Vec<Street>> {
        osm::streets(&degrees(area), &to_lambert72)
    }

    fn railways(&self, area: &Area) -> crate::Result<Vec<Railway>> {
        osm::railways(&degrees(area), &to_lambert72)
    }
}

fn place_from(body: &Value, address: &str) -> crate::Result<Place> {
    let not_found = || format!("no Flemish address matches \"{address}\" (Belgium is covered in Flanders only for now)");
    let result = &body["LocationResult"][0];
    let location = &result["Location"];
    Ok(Place {
        label: result["FormattedAddress"].as_str().ok_or_else(not_found)?.to_string(),
        x: location["X_Lambert72"].as_f64().ok_or_else(not_found)?,
        y: location["Y_Lambert72"].as_f64().ok_or_else(not_found)?,
        latitude: location["Lat_WGS84"].as_f64().ok_or_else(not_found)?,
        longitude: location["Lon_WGS84"].as_f64().ok_or_else(not_found)?,
    })
}

fn degrees(area: &Area) -> Degrees {
    osm::degrees_around(area, &to_wgs84, MARGIN_DEGREES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flemish_search_answer_gives_the_address_and_its_lambert_72_position() {
        let body = serde_json::json!({ "LocationResult": [{
            "FormattedAddress": "Meir 1, 2000 Antwerpen",
            "Location": { "Lat_WGS84": 51.2186, "Lon_WGS84": 4.4053, "X_Lambert72": 152_550.99, "Y_Lambert72": 212_073.06 },
        }] });

        let place = place_from(&body, "Meir 1, Antwerpen").unwrap();

        assert_eq!(place.label, "Meir 1, 2000 Antwerpen");
        assert!((place.x - 152_550.99).abs() < 0.01 && (place.y - 212_073.06).abs() < 0.01);
        assert!(place_from(&serde_json::json!({ "LocationResult": [] }), "nowhere").is_err());
    }
}
