mod grid;

use grid::{to_lv95, to_wgs84};
use super::shared::elevation::heights_from;
use super::shared::osm::{self, Degrees};
use super::shared::wms::{Service, plain};
use super::{Country, Facts, Place, Railway, Record, Street, Vegetation};
use crate::buildings::Building;
use crate::geo::area::Area;
use crate::geo::geometry::{Ring, encloses};
use crate::geo::grid::Grid;
use crate::lidar;
use crate::lidar::LidarPoint;
use crate::net::http::get;
use image::RgbImage;
use rayon::prelude::*;
use serde_json::Value;
use std::collections::HashMap;

const SEARCH: &str = "https://api3.geo.admin.ch/rest/services/api/SearchServer";
const REGISTER: &str = "https://api3.geo.admin.ch/rest/services/ech/MapServer/identify";
const REGISTER_PAGE: usize = 200;
const STAC: &str = "https://data.geo.admin.ch/api/stac/v1/collections";
const WMS: Service = Service {
    url: "https://wms.geo.admin.ch/",
    crs: "EPSG:2056",
    max_side: 4000,
    north_first: false,
};
const TILE_METERS: f64 = 1000.0;
const PHOTO_OF_1946: &str = "ch.swisstopo.swissimage-product_1946";

type TileHeights = ((u32, u32), Vec<f32>);

const VEGETATION: u8 = 3;
const HIGH_VEGETATION: u8 = 5;
const WIRE: u8 = 14;
const FACADE: u8 = 26;

fn shapes_the_scene(point: &LidarPoint) -> bool {
    !matches!(point.class, WIRE | FACADE)
}

fn vegetation_as_crowns(point: LidarPoint) -> LidarPoint {
    if point.class == VEGETATION {
        LidarPoint {
            class: HIGH_VEGETATION,
            ..point
        }
    } else {
        point
    }
}
const NO_DATA_BELOW: f32 = -1000.0;
const MARGIN_DEGREES: f64 = 0.0005;

pub struct Switzerland;

pub fn country() -> Box<dyn Country> {
    Box::new(Switzerland)
}

impl Country for Switzerland {
    fn code(&self) -> &'static str {
        "ch"
    }

    fn name(&self) -> &'static str {
        "Switzerland"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["switzerland", "suisse", "schweiz", "svizzera"]
    }

    fn time_zone(&self) -> &'static str {
        "Europe/Zurich"
    }

    fn coordinates(&self) -> &'static str {
        "LV95 (EPSG:2056)"
    }

    fn credit(&self) -> &'static str {
        "swisstopo swissSURFACE3D, SWISSIMAGE and swissALTI3D; Federal Statistical Office RegBL; OpenStreetMap contributors, ODbL"
    }

    fn locate(&self, address: &str) -> crate::Result<Place> {
        let body: Value = serde_json::from_slice(&get(
            SEARCH,
            &[
                ("searchText", address),
                ("type", "locations"),
                ("sr", "2056"),
                ("limit", "10"),
            ],
        )?)?;
        place_from(&body, address)
    }

    fn lidar(&self, area: &Area) -> crate::Result<Vec<LidarPoint>> {
        let tiles = newest_tiles(&items("ch.swisstopo.swisssurface3d", area)?, ".copc.laz");
        if tiles.iter().any(|tile| tile.url.is_none()) {
            return Ok(Vec::new());
        }
        let read: Vec<Vec<LidarPoint>> = tiles
            .par_iter()
            .filter_map(|tile| tile.url.as_deref())
            .map(|url| lidar::read_points(url, area))
            .collect::<crate::Result<_>>()?;
        Ok(read
            .into_iter()
            .flatten()
            .filter(shapes_the_scene)
            .map(vegetation_as_crowns)
            .collect())
    }

    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        WMS.photo("ch.swisstopo.swissimage", area, meters_per_pixel)
    }

    fn old_photos(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<Vec<(String, RgbImage)>> {
        let photo = WMS.photo(PHOTO_OF_1946, area, meters_per_pixel)?;
        Ok(if plain(&photo) { Vec::new() } else { vec![("1946".to_string(), photo)] })
    }

    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid> {
        let tiles = newest_tiles(&items("ch.swisstopo.swissalti3d", area)?, "_2_2056_5728.tif");
        let decoded: HashMap<[i64; 2], TileHeights> = tiles
            .par_iter()
            .filter_map(|tile| Some((tile.corner, tile.url.clone()?)))
            .map(|(corner, url)| -> crate::Result<([i64; 2], TileHeights)> {
                Ok((corner, heights_from(&get(&url, &[])?)?))
            })
            .collect::<crate::Result<_>>()?;
        let mut terrain = Grid::new(area, cell);
        let centers: Vec<(f64, f64)> = terrain.cell_centers().collect();
        for (x, y) in centers {
            let corner = [
                (x / TILE_METERS).floor() as i64,
                (y / TILE_METERS).floor() as i64,
            ];
            let Some(((width, height), heights)) = decoded.get(&corner) else {
                continue;
            };
            let step = TILE_METERS / *width as f64;
            let column = ((x - corner[0] as f64 * TILE_METERS) / step) as u32;
            let row = (((corner[1] + 1) as f64 * TILE_METERS - y) / step) as u32;
            if column < *width && row < *height {
                let value = heights[(row * width + column) as usize];
                if value > NO_DATA_BELOW {
                    terrain.set(x, y, value as f64);
                }
            }
        }
        terrain.fill_holes(0.0);
        Ok(terrain)
    }

    fn buildings(&self, area: &Area) -> crate::Result<Vec<Building>> {
        osm::buildings(&degrees(area), &to_lv95)
    }

    fn water(&self, area: &Area) -> crate::Result<Vec<Vec<Ring>>> {
        osm::water(&degrees(area), &to_lv95)
    }

    fn vegetation(&self, area: &Area) -> crate::Result<Vec<Vegetation>> {
        osm::vegetation(&degrees(area), &to_lv95)
    }

    fn streets(&self, area: &Area) -> crate::Result<Vec<Street>> {
        osm::streets(&degrees(area), &to_lv95)
    }

    fn railways(&self, area: &Area) -> crate::Result<Vec<Railway>> {
        osm::railways(&degrees(area), &to_lv95)
    }

    fn records(&self, area: &Area) -> crate::Result<Vec<Record>> {
        let buildings = self.buildings(area)?;
        let envelope = format!("{},{},{},{}", area.min_x, area.min_y, area.max_x, area.max_y);
        let limit = REGISTER_PAGE.to_string();
        let mut entries = Vec::new();
        for page in 0.. {
            let offset = (page * REGISTER_PAGE).to_string();
            let body: Value = serde_json::from_slice(&get(
                REGISTER,
                &[
                    ("geometryType", "esriGeometryEnvelope"),
                    ("geometry", envelope.as_str()),
                    ("mapExtent", envelope.as_str()),
                    ("imageDisplay", "500,500,96"),
                    ("tolerance", "0"),
                    ("layers", "all:ch.bfs.gebaeude_wohnungs_register"),
                    ("sr", "2056"),
                    ("returnGeometry", "false"),
                    ("limit", limit.as_str()),
                    ("offset", offset.as_str()),
                ],
            )?)?;
            let found = body["results"].as_array().map_or(0, Vec::len);
            entries.extend(register_entries_from(&body));
            if found < REGISTER_PAGE {
                break;
            }
        }
        Ok(records_from_register(&entries, &buildings))
    }
}

fn degrees(area: &Area) -> Degrees {
    let corners = [
        to_wgs84(area.min_x, area.min_y),
        to_wgs84(area.max_x, area.min_y),
        to_wgs84(area.max_x, area.max_y),
        to_wgs84(area.min_x, area.max_y),
    ];
    let latitudes = corners.map(|[latitude, _]| latitude);
    let longitudes = corners.map(|[_, longitude]| longitude);
    Degrees {
        south: latitudes.iter().copied().fold(f64::INFINITY, f64::min) - MARGIN_DEGREES,
        west: longitudes.iter().copied().fold(f64::INFINITY, f64::min) - MARGIN_DEGREES,
        north: latitudes.iter().copied().fold(f64::NEG_INFINITY, f64::max) + MARGIN_DEGREES,
        east: longitudes.iter().copied().fold(f64::NEG_INFINITY, f64::max) + MARGIN_DEGREES,
    }
}

fn place_from(body: &Value, address: &str) -> crate::Result<Place> {
    let not_found = || format!("no Swiss address matches \"{address}\"");
    let attributes = body["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|result| &result["attrs"])
        .find(|attributes| !spans_several_communes(attributes))
        .ok_or_else(not_found)?;
    Ok(Place {
        label: without_markup(attributes["label"].as_str().ok_or_else(not_found)?),
        x: attributes["y"].as_f64().ok_or_else(not_found)?,
        y: attributes["x"].as_f64().ok_or_else(not_found)?,
        latitude: attributes["lat"].as_f64().ok_or_else(not_found)?,
        longitude: attributes["lon"].as_f64().ok_or_else(not_found)?,
    })
}

fn register_entries_from(body: &Value) -> Vec<([f64; 2], u32)> {
    body["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|result| {
            let attributes = &result["attributes"];
            let built = attributes["gbauj"]
                .as_u64()
                .map(|year| year as u32)
                .or_else(|| period_year(attributes["gbaup"].as_u64()?))?;
            Some(([attributes["gkode"].as_f64()?, attributes["gkodn"].as_f64()?], built))
        })
        .collect()
}

fn period_year(code: u64) -> Option<u32> {
    Some(match code {
        8011 => 1900,
        8012 => 1932,
        8013 => 1953,
        8014 => 1965,
        8015 => 1975,
        8016 => 1983,
        8017 => 1988,
        8018 => 1993,
        8019 => 1998,
        8020 => 2003,
        8021 => 2008,
        8022 => 2013,
        8023 => 2018,
        _ => return None,
    })
}

fn records_from_register(entries: &[([f64; 2], u32)], buildings: &[Building]) -> Vec<Record> {
    buildings
        .iter()
        .filter_map(|building| {
            let built = entries
                .iter()
                .filter(|(point, _)| encloses(&building.rings, point[0], point[1]))
                .map(|&(_, built)| built)
                .min()?;
            Some(Record {
                outline: building.rings.clone(),
                facts: Facts {
                    built: Some(built),
                    ..Facts::default()
                },
            })
        })
        .collect()
}

fn spans_several_communes(attributes: &Value) -> bool {
    attributes["origin"] == "gazetteer"
        && attributes["label"]
            .as_str()
            .and_then(|label| label.split_once(") - "))
            .is_some_and(|(_, communes)| communes.contains(','))
}

fn without_markup(label: &str) -> String {
    let mut plain = String::new();
    let mut tag: Option<String> = None;
    let mut in_type = false;
    for character in label.chars() {
        match (&mut tag, character) {
            (None, '<') => tag = Some(String::new()),
            (Some(name), '>') => {
                match name.as_str() {
                    "i" => in_type = true,
                    "/i" => in_type = false,
                    _ => {}
                }
                tag = None;
            }
            (Some(name), _) => name.push(character),
            (None, _) if !in_type => plain.push(character),
            (None, _) => {}
        }
    }
    plain.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn items(collection: &str, area: &Area) -> crate::Result<Vec<Value>> {
    let bounds = degrees(area);
    let bbox = format!(
        "{},{},{},{}",
        bounds.west, bounds.south, bounds.east, bounds.north
    );
    let mut url = format!("{STAC}/{collection}/items");
    let mut query = vec![("bbox", bbox), ("limit", "100".to_string())];
    let mut found = Vec::new();
    loop {
        let pairs: Vec<(&str, &str)> = query.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let mut page: Value = serde_json::from_slice(&get(&url, &pairs)?)?;
        if let Value::Array(features) = page["features"].take() {
            found.extend(features);
        }
        let next = page["links"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|link| link["rel"] == "next")
            .and_then(|link| link["href"].as_str());
        match next {
            Some(next) => {
                url = next.to_string();
                query.clear();
            }
            None => return Ok(found),
        }
    }
}

struct Tile {
    corner: [i64; 2],
    url: Option<String>,
}

fn newest_tiles(items: &[Value], suffix: &str) -> Vec<Tile> {
    let mut newest: HashMap<[i64; 2], (u32, Option<String>)> = HashMap::new();
    for item in items {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        let parts: Vec<&str> = id.split('_').collect();
        let (Some(year), Some(corner)) = (
            parts.get(1).and_then(|year| year.parse::<u32>().ok()),
            parts.get(2).and_then(|corner| {
                let (east, north) = corner.split_once('-')?;
                Some([east.parse::<i64>().ok()?, north.parse::<i64>().ok()?])
            }),
        ) else {
            continue;
        };
        let url = item["assets"]
            .as_object()
            .into_iter()
            .flatten()
            .find(|(name, _)| name.ends_with(suffix))
            .and_then(|(_, asset)| asset["href"].as_str())
            .map(str::to_string);
        if newest.get(&corner).is_none_or(|(known, _)| year > *known) {
            newest.insert(corner, (year, url));
        }
    }
    let mut tiles: Vec<Tile> = newest
        .into_iter()
        .map(|(corner, (_, url))| Tile { corner, url })
        .collect();
    tiles.sort_by_key(|tile| tile.corner);
    tiles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swiss_vegetation_comes_as_tree_crowns_like_the_french_high_vegetation() {
        let leaf = LidarPoint {
            position: [0.0, 0.0, 12.0],
            class: 3,
        };
        let roof = LidarPoint {
            position: [0.0, 0.0, 15.0],
            class: 6,
        };

        assert_eq!(vegetation_as_crowns(leaf).class, 5);
        assert_eq!(vegetation_as_crowns(roof).class, 6);
    }

    #[test]
    fn facade_points_and_overhead_wires_stay_out_of_the_scene_while_roofs_shape_it() {
        let point = |class: u8| LidarPoint {
            position: [0.0, 0.0, 10.0],
            class,
        };

        assert!(!shapes_the_scene(&point(26)));
        assert!(!shapes_the_scene(&point(14)));
        assert!(shapes_the_scene(&point(6)));
        assert!(shapes_the_scene(&point(2)));
    }

    fn fixture(text: &str) -> Value {
        serde_json::from_str(text).unwrap()
    }

    #[test]
    fn a_swiss_search_answer_gives_the_plain_label_and_its_lv95_position() {
        let body = fixture(include_str!("fixtures/swisstopo/search.json"));

        let place = place_from(&body, "Bundesplatz 3 Bern").unwrap();

        assert!(place.label.starts_with("Bundesplatz 3"));
        assert!(!place.label.contains('<'));
        assert!((place.x - 2_600_423.0).abs() < 5.0 && (place.y - 1_199_521.0).abs() < 5.0);
        assert!((place.latitude - 46.9468).abs() < 0.001 && (place.longitude - 7.4442).abs() < 0.001);
    }

    #[test]
    fn a_building_takes_its_construction_year_from_the_register_or_the_middle_of_its_period() {
        let body = serde_json::json!({ "results": [
            { "attributes": { "gbauj": 1932, "gbaup": 8012, "gkode": 5.0, "gkodn": 5.0 } },
            { "attributes": { "gbauj": null, "gbaup": 8013, "gkode": 6.0, "gkodn": 6.0 } },
            { "attributes": { "gbauj": null, "gbaup": null, "gkode": 50.0, "gkodn": 5.0 } },
        ] });
        let square = |west: f64| vec![vec![[west, 0.0], [west + 10.0, 0.0], [west + 10.0, 10.0], [west, 10.0], [west, 0.0]]];
        let buildings = [
            Building { rings: square(0.0), ..Building::default() },
            Building { rings: square(45.0), ..Building::default() },
        ];

        let entries = register_entries_from(&body);
        let records = records_from_register(&entries, &buildings);

        assert_eq!(entries.iter().map(|&(_, built)| built).collect::<Vec<_>>(), [1932, 1953]);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].facts.built, Some(1932));
        assert_eq!(records[0].outline, buildings[0].rings);
    }

    #[test]
    fn a_whole_region_found_by_name_is_passed_over_for_the_place_behind_it() {
        let body = serde_json::json!({ "results": [
            { "attrs": { "origin": "gazetteer", "label": "<i>Grossregion</i> <b>Mittelland</b> (GE,VD) - Rothrist,Vevey,Bern",
                "y": 2_640_000.0, "x": 1_200_000.0, "lat": 47.0, "lon": 7.9 } },
            { "attrs": { "origin": "gazetteer", "label": "<i>Landschaftsname</i> <b>Riviera vaudoise</b> (FR,VD) - Vevey,Blonay - Saint-Légier",
                "y": 2_555_000.0, "x": 1_146_000.0, "lat": 46.47, "lon": 6.9 } },
            { "attrs": { "origin": "gazetteer", "label": "<i>Sakrales Gebaeude</i> <b>Cathédrale Saint-Nicolas</b> (FR) - Fribourg",
                "y": 2_578_960.0, "x": 1_183_850.0, "lat": 46.806, "lon": 7.163 } },
        ] });

        let place = place_from(&body, "Cathedrale Saint-Nicolas, Fribourg").unwrap();

        assert_eq!(place.label, "Cathédrale Saint-Nicolas (FR) - Fribourg");
        assert!(place_from(&serde_json::json!({ "results": [body["results"][0].clone()] }), "Mittelland").is_err());
    }

    #[test]
    fn the_newest_flight_of_each_lidar_tile_is_read_and_only_when_it_is_cloud_optimized() {
        let geneva = fixture(include_str!("fixtures/swisstopo/surface3d_geneva.json"));
        let bern = fixture(include_str!("fixtures/swisstopo/surface3d_bern.json"));

        let geneva_tiles = newest_tiles(geneva["features"].as_array().unwrap(), ".copc.laz");
        let bern_tiles = newest_tiles(bern["features"].as_array().unwrap(), ".copc.laz");

        assert!(!geneva_tiles.is_empty());
        assert!(geneva_tiles.iter().all(|tile| {
            tile.url.as_deref().is_some_and(|url| url.contains("_2025_") && url.ends_with(".copc.laz"))
        }));
        assert!(!bern_tiles.is_empty());
        assert!(bern_tiles.iter().all(|tile| tile.url.is_none()));
    }

    #[test]
    fn osm_buildings_and_streets_near_the_federal_palace_land_in_lv95() {
        let buildings = fixture(include_str!("fixtures/osm/buildings_bern.json"));
        let roads = fixture(include_str!("fixtures/osm/roads_bern.json"));

        let rings: Vec<Ring> = buildings["elements"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(osm_rings)
            .collect();
        let named_roads = roads["elements"].as_array().unwrap().len();

        assert!(!rings.is_empty());
        assert!(rings.iter().flatten().all(|&[east, north]| {
            (2_600_000.0..2_601_000.0).contains(&east) && (1_199_000.0..1_200_000.0).contains(&north)
        }));
        assert!(named_roads > 0);
    }

    fn osm_rings(element: &Value) -> Vec<Ring> {
        element["geometry"]
            .as_array()
            .map(|points| {
                vec![points
                    .iter()
                    .filter_map(|point| Some(to_lv95(point["lat"].as_f64()?, point["lon"].as_f64()?)))
                    .collect()]
            })
            .unwrap_or_default()
    }

    #[test]
    fn markup_is_taken_out_of_search_labels() {
        assert_eq!(without_markup("Bundesplatz 3 <b>3011 Bern</b>"), "Bundesplatz 3 3011 Bern");
        assert_eq!(
            without_markup("<i>Sakrales Gebaeude</i> <b>Cathédrale Saint-Nicolas</b> (FR) - Fribourg"),
            "Cathédrale Saint-Nicolas (FR) - Fribourg"
        );
    }
}
