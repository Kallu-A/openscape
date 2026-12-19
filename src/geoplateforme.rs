use crate::scene::Area;
use image::{ImageFormat, RgbImage};
use serde_json::Value;
use std::error::Error;
use std::thread;
use std::time::Duration;
use ureq::Body;
use ureq::http::Response;

pub struct AerialPhoto {
    pub jpeg: Vec<u8>,
    pub pixels: RgbImage,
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

pub fn building_outlines(area: &Area) -> Result<Vec<Vec<Vec<[f64; 2]>>>, Box<dyn Error>> {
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
            .query("PROPERTYNAME", "geometrie")
            .query("COUNT", "10000")
            .call()
    })?;
    let text = response.body_mut().with_config().limit(u64::MAX).read_to_string()?;
    let body: Value = serde_json::from_str(&text)?;
    let features = body["features"].as_array().ok_or("unexpected answer from the BD TOPO building index")?;
    Ok(features
        .iter()
        .map(|feature| {
            feature["geometry"]["coordinates"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_array)
                .flatten()
                .filter_map(Value::as_array)
                .map(|ring| {
                    ring.iter()
                        .filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?]))
                        .collect::<Vec<[f64; 2]>>()
                })
                .collect::<Vec<_>>()
        })
        .collect())
}

pub fn aerial_photo(area: &Area) -> Result<AerialPhoto, Box<dyn Error>> {
    let side = ((area.max_x - area.min_x) / 0.2).round().clamp(1.0, 5000.0) as u32;
    let bbox = format!("{},{},{},{}", area.min_x, area.min_y, area.max_x, area.max_y);
    let size = side.to_string();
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
            .query("WIDTH", &size)
            .query("HEIGHT", &size)
            .call()
    })?;
    let jpeg = response.body_mut().with_config().limit(u64::MAX).read_to_vec()?;
    let pixels = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg)?.to_rgb8();
    Ok(AerialPhoto { jpeg, pixels })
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
