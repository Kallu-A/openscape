use crate::grid::Grid;
use crate::scene::Area;
use image::{ImageFormat, RgbImage, imageops};
use rayon::prelude::*;
use serde_json::Value;
use std::error::Error;
use std::thread;
use std::time::Duration;
use ureq::Body;
use ureq::http::Response;

#[derive(Default)]
pub struct Building {
    pub rings: Vec<Vec<[f64; 2]>>,
    pub nature: String,
    pub usage: String,
    pub light: bool,
    pub floors: Option<f64>,
    pub height: Option<f64>,
    pub wall_material: Option<u32>,
}

pub struct Place {
    pub label: String,
    pub x: f64,
    pub y: f64,
}

pub fn locate(address: &str) -> Result<Place, Box<dyn Error>> {
    let mut response = call(|| {
        ureq::get("https://data.geopf.fr/geocodage/search")
            .query("q", address)
            .query("limit", "1")
            .call()
    })?;
    let body: Value = serde_json::from_str(&response.body_mut().read_to_string()?)?;
    let properties = &body["features"][0]["properties"];
    let not_found = || format!("no French address matches \"{address}\"");
    Ok(Place {
        label: properties["label"].as_str().ok_or_else(not_found)?.to_string(),
        x: properties["x"].as_f64().ok_or_else(not_found)?,
        y: properties["y"].as_f64().ok_or_else(not_found)?,
    })
}

pub fn lidar_tiles(area: &Area) -> Result<Vec<String>, Box<dyn Error>> {
    let bbox = format!(
        "{},{},{},{},urn:ogc:def:crs:EPSG::2154",
        area.min_x, area.min_y, area.max_x, area.max_y
    );
    let mut response = call(|| {
        ureq::get("https://data.geopf.fr/wfs/ows")
            .query("SERVICE", "WFS")
            .query("VERSION", "2.0.0")
            .query("REQUEST", "GetFeature")
            .query("TYPENAMES", "IGNF_LIDAR-HD_METADONNEE:metadata")
            .query("OUTPUTFORMAT", "application/json")
            .query("SRSNAME", "EPSG:2154")
            .query("BBOX", &bbox)
            .query("PROPERTYNAME", "url_npl")
            .call()
    })?;
    let body: Value = serde_json::from_str(&response.body_mut().read_to_string()?)?;
    let features = body["features"].as_array().ok_or("unexpected answer from the LiDAR HD tile index")?;
    Ok(features
        .iter()
        .filter_map(|feature| feature["properties"]["url_npl"].as_str())
        .map(|url| url.replacen("http://", "https://", 1))
        .collect())
}

pub fn buildings(area: &Area) -> Result<Vec<Building>, Box<dyn Error>> {
    let bbox = format!(
        "{},{},{},{},urn:ogc:def:crs:EPSG::2154",
        area.min_x, area.min_y, area.max_x, area.max_y
    );
    let mut response = call(|| {
        ureq::get("https://data.geopf.fr/wfs/ows")
            .query("SERVICE", "WFS")
            .query("VERSION", "2.0.0")
            .query("REQUEST", "GetFeature")
            .query("TYPENAMES", "BDTOPO_V3:batiment")
            .query("OUTPUTFORMAT", "application/json")
            .query("SRSNAME", "EPSG:2154")
            .query("BBOX", &bbox)
            .query(
                "PROPERTYNAME",
                "geometrie,nature,usage_1,construction_legere,nombre_d_etages,hauteur,materiaux_des_murs",
            )
            .query("COUNT", "10000")
            .call()
    })?;
    let text = response.body_mut().with_config().limit(u64::MAX).read_to_string()?;
    let body: Value = serde_json::from_str(&text)?;
    let features = body["features"].as_array().ok_or("unexpected answer from the BD TOPO building index")?;
    Ok(features
        .iter()
        .map(|feature| {
            let properties = &feature["properties"];
            Building {
                rings: rings(&feature["geometry"]),
                nature: properties["nature"].as_str().unwrap_or_default().to_string(),
                usage: properties["usage_1"].as_str().unwrap_or_default().to_string(),
                light: properties["construction_legere"].as_bool().unwrap_or(false),
                floors: properties["nombre_d_etages"].as_f64(),
                height: properties["hauteur"].as_f64(),
                wall_material: properties["materiaux_des_murs"]
                    .as_str()
                    .and_then(|code| code.chars().next())
                    .and_then(|digit| digit.to_digit(10)),
            }
        })
        .collect())
}

pub fn water(area: &Area) -> Result<Vec<Vec<Vec<[f64; 2]>>>, Box<dyn Error>> {
    let bbox = format!(
        "{},{},{},{},urn:ogc:def:crs:EPSG::2154",
        area.min_x, area.min_y, area.max_x, area.max_y
    );
    let mut response = call(|| {
        ureq::get("https://data.geopf.fr/wfs/ows")
            .query("SERVICE", "WFS")
            .query("VERSION", "2.0.0")
            .query("REQUEST", "GetFeature")
            .query("TYPENAMES", "BDTOPO_V3:surface_hydrographique")
            .query("OUTPUTFORMAT", "application/json")
            .query("SRSNAME", "EPSG:2154")
            .query("BBOX", &bbox)
            .query("PROPERTYNAME", "geometrie,position_par_rapport_au_sol")
            .query("COUNT", "1000")
            .call()
    })?;
    let text = response.body_mut().with_config().limit(u64::MAX).read_to_string()?;
    let body: Value = serde_json::from_str(&text)?;
    let features = body["features"].as_array().ok_or("unexpected answer from the BD TOPO water index")?;
    Ok(features
        .iter()
        .filter(|feature| feature["properties"]["position_par_rapport_au_sol"].as_str() == Some("0"))
        .map(|feature| rings(&feature["geometry"]))
        .collect())
}

pub struct Vegetation {
    pub nature: String,
    pub rings: Vec<Vec<[f64; 2]>>,
}

pub fn vegetation(area: &Area) -> Result<Vec<Vegetation>, Box<dyn Error>> {
    let bbox = format!(
        "{},{},{},{},urn:ogc:def:crs:EPSG::2154",
        area.min_x, area.min_y, area.max_x, area.max_y
    );
    let mut response = call(|| {
        ureq::get("https://data.geopf.fr/wfs/ows")
            .query("SERVICE", "WFS")
            .query("VERSION", "2.0.0")
            .query("REQUEST", "GetFeature")
            .query("TYPENAMES", "BDTOPO_V3:zone_de_vegetation")
            .query("OUTPUTFORMAT", "application/json")
            .query("SRSNAME", "EPSG:2154")
            .query("BBOX", &bbox)
            .query("PROPERTYNAME", "geometrie,nature")
            .query("COUNT", "5000")
            .call()
    })?;
    let text = response.body_mut().with_config().limit(u64::MAX).read_to_string()?;
    let body: Value = serde_json::from_str(&text)?;
    let features = body["features"].as_array().ok_or("unexpected answer from the BD TOPO vegetation index")?;
    Ok(features
        .iter()
        .map(|feature| Vegetation {
            nature: feature["properties"]["nature"].as_str().unwrap_or_default().to_string(),
            rings: rings(&feature["geometry"]),
        })
        .collect())
}

pub fn terrain(area: &Area, cell: f64) -> Result<Grid, Box<dyn Error>> {
    let mut terrain = Grid::new(area, cell);
    let (columns, rows) = (terrain.columns() as u32, terrain.rows() as u32);
    let tile = 2000;
    let pieces: Vec<(u32, u32)> = (0..rows.div_ceil(tile))
        .flat_map(|row| (0..columns.div_ceil(tile)).map(move |column| (column * tile, row * tile)))
        .collect();
    let downloaded: Vec<Result<(u32, u32, u32, u32, Vec<f32>), String>> = pieces
        .par_iter()
        .map(|&(left, top)| {
            let (width, height) = (tile.min(columns - left), tile.min(rows - top));
            let top_edge = area.min_y + (rows - top) as f64 * cell;
            let bbox = format!(
                "{},{},{},{}",
                area.min_x + left as f64 * cell,
                top_edge - height as f64 * cell,
                area.min_x + (left + width) as f64 * cell,
                top_edge
            );
            let (width_text, height_text) = (width.to_string(), height.to_string());
            let download = || -> Result<Vec<f32>, Box<dyn Error>> {
                let mut response = call(|| {
                    ureq::get("https://data.geopf.fr/wms-r")
                        .query("SERVICE", "WMS")
                        .query("VERSION", "1.3.0")
                        .query("REQUEST", "GetMap")
                        .query("LAYERS", "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES")
                        .query("STYLES", "")
                        .query("FORMAT", "image/x-bil;bits=32")
                        .query("CRS", "EPSG:2154")
                        .query("BBOX", &bbox)
                        .query("WIDTH", &width_text)
                        .query("HEIGHT", &height_text)
                        .call()
                })?;
                let bytes = response.body_mut().with_config().limit(u64::MAX).read_to_vec()?;
                Ok(bytes.chunks_exact(4).map(|value| f32::from_le_bytes([value[0], value[1], value[2], value[3]])).collect())
            };
            download().map(|heights| (left, top, width, height, heights)).map_err(|error| error.to_string())
        })
        .collect();
    for piece in downloaded {
        let (left, top, width, height, heights) = piece?;
        for row in 0..height {
            for column in 0..width {
                let Some(&value) = heights.get((row * width + column) as usize) else {
                    continue;
                };
                if value > -1000.0 {
                    let x = area.min_x + ((left + column) as f64 + 0.5) * cell;
                    let y = area.min_y + ((rows - top - row) as f64 - 0.5) * cell;
                    terrain.set(x, y, value as f64);
                }
            }
        }
    }
    terrain.fill_holes(0.0);
    Ok(terrain)
}

fn rings(geometry: &Value) -> Vec<Vec<[f64; 2]>> {
    let polygons: Vec<&Value> = if geometry["type"] == "Polygon" {
        vec![&geometry["coordinates"]]
    } else {
        geometry["coordinates"].as_array().into_iter().flatten().collect()
    };
    polygons
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_array)
        .map(|ring| {
            ring.iter()
                .filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?]))
                .collect::<Vec<[f64; 2]>>()
        })
        .collect()
}

pub fn aerial_photo(area: &Area, meters_per_pixel: f64) -> Result<RgbImage, Box<dyn Error>> {
    let side = ((area.max_x - area.min_x) / meters_per_pixel).round().clamp(1.0, 12_000.0) as u32;
    let meters_per_pixel = (area.max_x - area.min_x) / side as f64;
    let tiles = side.div_ceil(4000);
    let tile = side.div_ceil(tiles);
    let pieces: Vec<(u32, u32)> = (0..tiles).flat_map(|row| (0..tiles).map(move |column| (column, row))).collect();
    let downloaded: Vec<Result<(i64, i64, RgbImage), String>> = pieces
        .par_iter()
        .map(|&(column, row)| {
            let (left, top) = (column * tile, row * tile);
            let (width, height) = (tile.min(side - left), tile.min(side - top));
            let bbox = format!(
                "{},{},{},{}",
                area.min_x + left as f64 * meters_per_pixel,
                area.max_y - (top + height) as f64 * meters_per_pixel,
                area.min_x + (left + width) as f64 * meters_per_pixel,
                area.max_y - top as f64 * meters_per_pixel
            );
            let (width_text, height_text) = (width.to_string(), height.to_string());
            let download = || -> Result<RgbImage, Box<dyn Error>> {
                let mut response = call(|| {
                    ureq::get("https://data.geopf.fr/wms-r")
                        .query("SERVICE", "WMS")
                        .query("VERSION", "1.3.0")
                        .query("REQUEST", "GetMap")
                        .query("LAYERS", "ORTHOIMAGERY.ORTHOPHOTOS")
                        .query("STYLES", "")
                        .query("FORMAT", "image/jpeg")
                        .query("CRS", "EPSG:2154")
                        .query("BBOX", &bbox)
                        .query("WIDTH", &width_text)
                        .query("HEIGHT", &height_text)
                        .call()
                })?;
                let jpeg = response.body_mut().with_config().limit(u64::MAX).read_to_vec()?;
                Ok(image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg)?.to_rgb8())
            };
            download().map(|piece| (left as i64, top as i64, piece)).map_err(|error| error.to_string())
        })
        .collect();
    let mut photo = RgbImage::new(side, side);
    for piece in downloaded {
        let (left, top, piece) = piece?;
        imageops::replace(&mut photo, &piece, left, top);
    }
    Ok(photo)
}

pub fn call(
    request: impl Fn() -> Result<Response<Body>, ureq::Error>,
) -> Result<Response<Body>, ureq::Error> {
    let mut attempt = 1;
    loop {
        match request() {
            Err(ureq::Error::StatusCode(429 | 500..=599)) if attempt < 5 => {
                thread::sleep(Duration::from_secs(attempt));
                attempt += 1;
            }
            result => return result,
        }
    }
}
