mod grid;

use grid::{to_puwg92, to_wgs84};
use super::shared::elevation::{self, Coverage};
use super::shared::osm::{self, Degrees};
use super::shared::wms::Service;
use super::{Country, Place, Railway, Street, Vegetation};
use crate::buildings::Building;
use crate::geo::area::Area;
use crate::geo::geometry::Ring;
use crate::geo::grid::Grid;
use crate::lidar::LidarPoint;
use crate::net::http::{get, get_in_pieces};
use image::RgbImage;
use rayon::prelude::*;
use serde_json::Value;

const ADDRESS_SERVICE: &str = "https://services.gugik.gov.pl/uug/";
const LEAST_ACCURACY: f64 = 0.6;
const SURFACE_SHEETS: &str = "https://mapy.geoportal.gov.pl/wss/service/PZGIK/NumerycznyModelPokryciaTerenuEVRF2007/WFS/Skorowidze";
const SURFACE_YEARS: std::ops::RangeInclusive<u32> = 2019..=2026;
const TERRAIN: Coverage = Coverage {
    url: "https://mapy.geoportal.gov.pl/wss/service/PZGIK/NMT/GRID1/WCS/DigitalTerrainModelFormatTIFF",
    name: "DTM_PL-KRON86-NH_TIFF",
    crs: "EPSG:2180",
    format: "image/tiff",
};
const ELEVATION_CELL: f64 = 0.5;
const PHOTO: Service = Service {
    url: "https://mapy.geoportal.gov.pl/wss/service/PZGIK/ORTO/WMS/HighResolution",
    crs: "EPSG:2180",
    max_side: 4000,
    north_first: true,
};
const MARGIN_DEGREES: f64 = 0.0005;

pub struct Poland;

pub fn country() -> Box<dyn Country> {
    Box::new(Poland)
}

impl Country for Poland {
    fn code(&self) -> &'static str {
        "pl"
    }

    fn name(&self) -> &'static str {
        "Poland"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["poland", "polska", "pologne"]
    }

    fn time_zone(&self) -> &'static str {
        "Europe/Warsaw"
    }

    fn coordinates(&self) -> &'static str {
        "PUWG 1992 (EPSG:2180)"
    }

    fn credit(&self) -> &'static str {
        "GUGiK: NMT, NMPT, ortofotomapa, PRG addresses; OpenStreetMap contributors, ODbL"
    }

    fn locate(&self, address: &str) -> crate::Result<Place> {
        let body: Value = serde_json::from_slice(&get(ADDRESS_SERVICE, &[("request", "GetAddress"), ("address", address)])?)?;
        place_from(&body, address)
    }

    fn lidar(&self, area: &Area) -> crate::Result<Vec<LidarPoint>> {
        let surface = surface(area)?;
        let terrain = elevation::read(&TERRAIN, area, ELEVATION_CELL)?;
        let buildings = self.buildings(area).unwrap_or_default();
        Ok(elevation::points_from(&surface, &terrain, &buildings))
    }

    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        PHOTO.photo("Raster", area, meters_per_pixel)
    }

    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid> {
        let mut terrain = elevation::read(&TERRAIN, area, cell)?;
        terrain.fill_holes(0.0);
        Ok(terrain)
    }

    fn buildings(&self, area: &Area) -> crate::Result<Vec<Building>> {
        osm::buildings(&degrees(area), &to_puwg92)
    }

    fn water(&self, area: &Area) -> crate::Result<Vec<Vec<Ring>>> {
        osm::water(&degrees(area), &to_puwg92)
    }

    fn vegetation(&self, area: &Area) -> crate::Result<Vec<Vegetation>> {
        osm::vegetation(&degrees(area), &to_puwg92)
    }

    fn streets(&self, area: &Area) -> crate::Result<Vec<Street>> {
        osm::streets(&degrees(area), &to_puwg92)
    }

    fn railways(&self, area: &Area) -> crate::Result<Vec<Railway>> {
        osm::railways(&degrees(area), &to_puwg92)
    }
}

struct SheetEntry {
    year: u32,
    low: [f64; 2],
    high: [f64; 2],
    url: String,
}

impl SheetEntry {
    fn covers(&self, x: f64, y: f64) -> bool {
        (self.low[0]..=self.high[0]).contains(&x) && (self.low[1]..=self.high[1]).contains(&y)
    }
}

fn surface(area: &Area) -> crate::Result<Grid> {
    let bbox = format!("{},{},{},{},EPSG:2180", area.min_y, area.min_x, area.max_y, area.max_x);
    let mut entries: Vec<SheetEntry> = SURFACE_YEARS
        .into_par_iter()
        .map(|year| -> crate::Result<Vec<SheetEntry>> {
            let layer = format!("gugik:SkorowidzNMPT{year}");
            let body = get(
                SURFACE_SHEETS,
                &[
                    ("SERVICE", "WFS"),
                    ("VERSION", "1.1.0"),
                    ("REQUEST", "GetFeature"),
                    ("TYPENAME", layer.as_str()),
                    ("SRSNAME", "EPSG:2180"),
                    ("BBOX", bbox.as_str()),
                ],
            )?;
            Ok(sheet_entries_from(&String::from_utf8_lossy(&body)))
        })
        .collect::<crate::Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect();
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.year));
    let mut grid = Grid::new(area, ELEVATION_CELL);
    let centers: Vec<(f64, f64)> = grid.cell_centers().collect();
    let mut claimed = vec![false; centers.len()];
    let likely: Vec<&str> = entries
        .iter()
        .filter(|entry| {
            let mut claims = false;
            for (index, &(x, y)) in centers.iter().enumerate() {
                if !claimed[index] && entry.covers(x, y) {
                    claimed[index] = true;
                    claims = true;
                }
            }
            claims
        })
        .map(|entry| entry.url.as_str())
        .collect();
    let mut fetched: Vec<(&str, elevation::Sheet)> = likely
        .into_par_iter()
        .map(|url| Ok((url, elevation::ascii_sheet_from(&get_in_pieces(url)?)?)))
        .collect::<crate::Result<_>>()?;
    for entry in &entries {
        let missing: Vec<(f64, f64)> = centers.iter().copied().filter(|&(x, y)| entry.covers(x, y) && grid.at(x, y).is_nan()).collect();
        if missing.is_empty() {
            continue;
        }
        let sheet = match fetched.iter().position(|(url, _)| *url == entry.url) {
            Some(index) => fetched.swap_remove(index).1,
            None => elevation::ascii_sheet_from(&get_in_pieces(&entry.url)?)?,
        };
        for (x, y) in missing {
            let height = sheet.at(x, y);
            if !height.is_nan() {
                grid.set(x, y, height);
            }
        }
    }
    Ok(grid)
}

fn sheet_entries_from(gml: &str) -> Vec<SheetEntry> {
    gml.split("<gml:featureMember>")
        .skip(1)
        .filter_map(|member| {
            let corner = |tag: &str| -> Option<[f64; 2]> {
                let (north, east) = text_in(member, tag)?.split_once(' ')?;
                Some([east.trim().parse().ok()?, north.trim().parse().ok()?])
            };
            Some(SheetEntry {
                year: text_in(member, "gugik:akt_rok")?.trim().parse().ok()?,
                low: corner("gml:lowerCorner")?,
                high: corner("gml:upperCorner")?,
                url: text_in(member, "gugik:url_do_pobrania")?.trim().to_string(),
            })
        })
        .collect()
}

fn text_in<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let start = xml.find(&format!("<{tag}>"))? + tag.len() + 2;
    let length = xml[start..].find(&format!("</{tag}>"))?;
    Some(&xml[start..start + length])
}

fn place_from(body: &Value, address: &str) -> crate::Result<Place> {
    let not_found = || format!("no Polish address matches \"{address}\" (write it as \"City, Street Number\" with its Polish letters)");
    let found = &body["results"]["1"];
    let number = |field: &str| found[field].as_str().and_then(|text| text.parse::<f64>().ok());
    if number("accuracy").is_none_or(|accuracy| accuracy < LEAST_ACCURACY) {
        return Err(not_found().into());
    }
    let (x, y) = number("x").zip(number("y")).ok_or_else(not_found)?;
    let city = found["city"].as_str().ok_or_else(not_found)?;
    let house = found["number"].as_str().unwrap_or_default();
    let label = match found["street"].as_str() {
        Some(street) => format!("{street} {house}, {city}"),
        None => format!("{city} {house}"),
    };
    let [latitude, longitude] = to_wgs84(x, y);
    Ok(Place {
        label: label.trim().to_string(),
        x,
        y,
        latitude,
        longitude,
    })
}

fn degrees(area: &Area) -> Degrees {
    osm::degrees_around(area, &to_wgs84, MARGIN_DEGREES)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_surface_sheet_of_the_index_brings_its_year_its_extent_east_first_and_its_download() {
        let gml = "<wfs:FeatureCollection><gml:featureMember><gugik:SkorowidzNMPT2025>\
            <gml:boundedBy><gml:Envelope srsName=\"EPSG:2180\">\
            <gml:lowerCorner>244336.24 567051.02</gml:lowerCorner><gml:upperCorner>246680.46 569316.05</gml:upperCorner>\
            </gml:Envelope></gml:boundedBy><gugik:akt_rok>2025</gugik:akt_rok>\
            <gugik:url_do_pobrania>https://opendata.geoportal.gov.pl/NumDaneWys/NMPT/83136/sheet.asc</gugik:url_do_pobrania>\
            </gugik:SkorowidzNMPT2025></gml:featureMember></wfs:FeatureCollection>";

        let entries = sheet_entries_from(gml);

        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].year, 2025);
        assert_eq!(entries[0].low, [567_051.02, 244_336.24]);
        assert_eq!(entries[0].high, [569_316.05, 246_680.46]);
        assert!(entries[0].url.ends_with("/sheet.asc"));
    }

    #[test]
    fn a_polish_address_answer_gives_the_place_and_a_loose_match_is_refused() {
        let found = |accuracy: &str, street: &str| serde_json::json!({ "results": { "1": {
            "city": "Kraków", "street": street, "number": "10",
            "x": "567231.47", "y": "244363.25", "accuracy": accuracy,
        } } });

        let place = place_from(&found("1", "Floriańska"), "Kraków, Floriańska 10").unwrap();

        assert_eq!(place.label, "Floriańska 10, Kraków");
        assert!((place.x - 567_231.47).abs() < 0.001 && (place.y - 244_363.25).abs() < 0.001);
        assert!((place.latitude - 50.062_7).abs() < 1e-3 && (place.longitude - 19.939_6).abs() < 1e-3);
        assert!(place_from(&found("0.5", "ulica Mieszka Starego"), "Warszawa, Rynek Starego Miasta 13").is_err());
        assert!(place_from(&serde_json::json!({ "found objects": 0 }), "nowhere").is_err());
    }
}
