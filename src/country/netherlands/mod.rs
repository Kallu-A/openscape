mod grid;

use grid::{to_rd, to_wgs84};
use super::shared::elevation::{self, Coverage};
use super::shared::osm::{self, Degrees};
use super::shared::wms::Service;
use super::{Country, Facts, Place, Railway, Record, Street, Vegetation};
use crate::buildings::Building;
use crate::geo::area::Area;
use crate::geo::geometry::Ring;
use crate::geo::grid::Grid;
use crate::lidar::LidarPoint;
use crate::net::http::get;
use image::RgbImage;
use serde_json::Value;

const LOCATION_SERVER: &str = "https://api.pdok.nl/bzk/locatieserver/search/v3_1/free";
const SURFACE: Coverage = Coverage {
    url: "https://service.pdok.nl/rws/ahn/wcs/v1_0",
    name: "dsm_05m",
    crs: "EPSG:28992",
    format: "GeoTIFF",
};
const TERRAIN: Coverage = Coverage {
    name: "dtm_05m",
    ..SURFACE
};
const ELEVATION_CELL: f64 = 0.5;
const PHOTO: Service = Service {
    url: "https://service.pdok.nl/hwh/luchtfotorgb/wms/v1_0",
    crs: "EPSG:28992",
    max_side: 4000,
    north_first: false,
};
const BUILDING_REGISTER: &str = "https://service.pdok.nl/lv/bag/wfs/v2_0";
const REGISTER_PAGE: usize = 1000;
const OLDEST_RECORDED_YEAR: u64 = 1000;
const MARGIN_DEGREES: f64 = 0.0005;

pub struct Netherlands;

pub fn country() -> Box<dyn Country> {
    Box::new(Netherlands)
}

impl Country for Netherlands {
    fn code(&self) -> &'static str {
        "nl"
    }

    fn name(&self) -> &'static str {
        "Netherlands"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["netherlands", "nederland", "pays-bas"]
    }

    fn time_zone(&self) -> &'static str {
        "Europe/Amsterdam"
    }

    fn coordinates(&self) -> &'static str {
        "RD New (EPSG:28992)"
    }

    fn credit(&self) -> &'static str {
        "PDOK: AHN, Beeldmateriaal Nederland, Kadaster BAG; OpenStreetMap contributors, ODbL"
    }

    fn locate(&self, address: &str) -> crate::Result<Place> {
        let body: Value = serde_json::from_slice(&get(
            LOCATION_SERVER,
            &[("q", address), ("rows", "1"), ("fl", "weergavenaam,centroide_rd,centroide_ll")],
        )?)?;
        place_from(&body, address)
    }

    fn lidar(&self, area: &Area) -> crate::Result<Vec<LidarPoint>> {
        let surface = elevation::read(&SURFACE, area, ELEVATION_CELL)?;
        let terrain = elevation::read(&TERRAIN, area, ELEVATION_CELL)?;
        let buildings = self.buildings(area).unwrap_or_default();
        Ok(elevation::points_from(&surface, &terrain, &buildings))
    }

    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        PHOTO.photo("Actueel_orthoHR", area, meters_per_pixel)
    }

    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid> {
        let mut terrain = elevation::read(&TERRAIN, area, cell)?;
        terrain.fill_holes(0.0);
        Ok(terrain)
    }

    fn buildings(&self, area: &Area) -> crate::Result<Vec<Building>> {
        osm::buildings(&degrees(area), &to_rd)
    }

    fn water(&self, area: &Area) -> crate::Result<Vec<Vec<Ring>>> {
        osm::water(&degrees(area), &to_rd)
    }

    fn vegetation(&self, area: &Area) -> crate::Result<Vec<Vegetation>> {
        osm::vegetation(&degrees(area), &to_rd)
    }

    fn streets(&self, area: &Area) -> crate::Result<Vec<Street>> {
        osm::streets(&degrees(area), &to_rd)
    }

    fn railways(&self, area: &Area) -> crate::Result<Vec<Railway>> {
        osm::railways(&degrees(area), &to_rd)
    }

    fn records(&self, area: &Area) -> crate::Result<Vec<Record>> {
        let bbox = format!("{},{},{},{},EPSG:28992", area.min_x, area.min_y, area.max_x, area.max_y);
        let count = REGISTER_PAGE.to_string();
        let mut records = Vec::new();
        for page in 0.. {
            let start = (page * REGISTER_PAGE).to_string();
            let body: Value = serde_json::from_slice(&get(
                BUILDING_REGISTER,
                &[
                    ("service", "WFS"),
                    ("version", "2.0.0"),
                    ("request", "GetFeature"),
                    ("typeNames", "bag:pand"),
                    ("outputFormat", "application/json"),
                    ("srsName", "EPSG:28992"),
                    ("bbox", bbox.as_str()),
                    ("count", count.as_str()),
                    ("startIndex", start.as_str()),
                ],
            )?)?;
            let found = body["features"].as_array().map_or(0, Vec::len);
            records.extend(records_from(&body));
            if found < REGISTER_PAGE {
                break;
            }
        }
        Ok(records)
    }
}

fn place_from(body: &Value, address: &str) -> crate::Result<Place> {
    let not_found = || format!("no Dutch address matches \"{address}\"");
    let found = &body["response"]["docs"][0];
    let point = |field: &str| -> Option<[f64; 2]> {
        let inside = found[field].as_str()?.strip_prefix("POINT(")?.strip_suffix(')')?;
        let (first, second) = inside.split_once(' ')?;
        Some([first.parse().ok()?, second.parse().ok()?])
    };
    let [x, y] = point("centroide_rd").ok_or_else(not_found)?;
    let [longitude, latitude] = point("centroide_ll").ok_or_else(not_found)?;
    Ok(Place {
        label: found["weergavenaam"].as_str().ok_or_else(not_found)?.to_string(),
        x,
        y,
        latitude,
        longitude,
    })
}

fn records_from(body: &Value) -> Vec<Record> {
    body["features"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|feature| {
            let built = feature["properties"]["bouwjaar"].as_u64().filter(|&year| year >= OLDEST_RECORDED_YEAR)?;
            let outline: Vec<Ring> = feature["geometry"]["coordinates"]
                .as_array()?
                .iter()
                .map(|ring| {
                    ring.as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?]))
                        .collect()
                })
                .collect();
            Some(Record {
                outline,
                facts: Facts {
                    built: Some(built as u32),
                    ..Facts::default()
                },
            })
        })
        .collect()
}

fn degrees(area: &Area) -> Degrees {
    osm::degrees_around(area, &to_wgs84, MARGIN_DEGREES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dutch_search_answer_gives_the_place_and_its_rd_position() {
        let body = serde_json::json!({ "response": { "docs": [{
            "weergavenaam": "Dam, Amsterdam",
            "centroide_ll": "POINT(4.89304433 52.37297089)",
            "centroide_rd": "POINT(121347.914 487347.519)",
        }] } });

        let place = place_from(&body, "Dam 1 Amsterdam").unwrap();

        assert_eq!(place.label, "Dam, Amsterdam");
        assert!((place.x - 121_347.914).abs() < 0.001 && (place.y - 487_347.519).abs() < 0.001);
        assert!((place.latitude - 52.372_970_89).abs() < 1e-9 && (place.longitude - 4.893_044_33).abs() < 1e-9);
        assert!(place_from(&serde_json::json!({ "response": { "docs": [] } }), "nowhere").is_err());
    }

    #[test]
    fn each_registered_building_brings_its_outline_and_construction_year() {
        let body = serde_json::json!({ "features": [
            { "properties": { "bouwjaar": 1916 }, "geometry": { "type": "Polygon",
                "coordinates": [[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]]] } },
            { "properties": { "bouwjaar": null }, "geometry": { "type": "Polygon",
                "coordinates": [[[20.0, 0.0], [30.0, 0.0], [30.0, 10.0], [20.0, 0.0]]] } },
        ] });

        let records = records_from(&body);

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].facts.built, Some(1916));
        assert_eq!(records[0].outline[0][1], [10.0, 0.0]);
    }
}
