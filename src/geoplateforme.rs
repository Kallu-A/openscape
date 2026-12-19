use crate::geometry::Ring;
use crate::grid::Grid;
use crate::scene::Area;
use image::{ImageFormat, RgbImage, imageops};
use rayon::prelude::*;
use serde_json::Value;
use std::thread;
use std::time::Duration;
use ureq::Body;
use ureq::http::Response;

const GEOCODER: &str = "https://data.geopf.fr/geocodage/search";
const WFS: &str = "https://data.geopf.fr/wfs/ows";
const WMS: &str = "https://data.geopf.fr/wms-r";
const LAMBERT_93: &str = "EPSG:2154";
const MAX_WMS_SIDE: u32 = 4000;
const MAX_PHOTO_SIDE: f64 = 12_000.0;
const NO_DATA_BELOW: f32 = -1000.0;

#[derive(Default)]
pub struct Building {
    pub rings: Vec<Ring>,
    pub nature: String,
    pub usage: String,
    pub light: bool,
    pub floors: Option<f64>,
    pub height: Option<f64>,
    pub wall_material: Option<u32>,
}

pub struct Vegetation {
    pub nature: String,
    pub rings: Vec<Ring>,
}

pub struct Place {
    pub label: String,
    pub x: f64,
    pub y: f64,
}

pub fn locate(address: &str) -> crate::Result<Place> {
    let mut response = call(|| ureq::get(GEOCODER).query("q", address).query("limit", "1").call())?;
    let body: Value = serde_json::from_str(&response.body_mut().read_to_string()?)?;
    let properties = &body["features"][0]["properties"];
    let not_found = || format!("no French address matches \"{address}\"");
    Ok(Place {
        label: properties["label"].as_str().ok_or_else(not_found)?.to_string(),
        x: properties["x"].as_f64().ok_or_else(not_found)?,
        y: properties["y"].as_f64().ok_or_else(not_found)?,
    })
}

pub fn lidar_tiles(area: &Area) -> crate::Result<Vec<String>> {
    Ok(features("IGNF_LIDAR-HD_METADONNEE:metadata", "url_npl", None, area)?
        .iter()
        .filter_map(|feature| feature["properties"]["url_npl"].as_str())
        .map(|url| url.replacen("http://", "https://", 1))
        .collect())
}

pub fn buildings(area: &Area) -> crate::Result<Vec<Building>> {
    let properties = "geometrie,nature,usage_1,construction_legere,nombre_d_etages,hauteur,materiaux_des_murs";
    Ok(features("BDTOPO_V3:batiment", properties, Some(10_000), area)?
        .iter()
        .map(|feature| {
            let properties = &feature["properties"];
            Building {
                rings: rings(&feature["geometry"]),
                nature: text(&properties["nature"]),
                usage: text(&properties["usage_1"]),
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

pub fn water(area: &Area) -> crate::Result<Vec<Vec<Ring>>> {
    Ok(features("BDTOPO_V3:surface_hydrographique", "geometrie,position_par_rapport_au_sol", Some(1000), area)?
        .iter()
        .filter(|feature| feature["properties"]["position_par_rapport_au_sol"].as_str() == Some("0"))
        .map(|feature| rings(&feature["geometry"]))
        .collect())
}

pub fn vegetation(area: &Area) -> crate::Result<Vec<Vegetation>> {
    Ok(features("BDTOPO_V3:zone_de_vegetation", "geometrie,nature", Some(5000), area)?
        .iter()
        .map(|feature| Vegetation { nature: text(&feature["properties"]["nature"]), rings: rings(&feature["geometry"]) })
        .collect())
}

pub fn terrain(area: &Area, cell: f64) -> crate::Result<Grid> {
    let mut terrain = Grid::new(area, cell);
    let (columns, rows) = (terrain.columns() as u32, terrain.rows() as u32);
    let north = area.min_y + rows as f64 * cell;
    let downloaded: Vec<(Piece, Vec<f32>)> = pieces(columns, rows)
        .into_par_iter()
        .map(|piece| -> crate::Result<(Piece, Vec<f32>)> {
            let bytes = get_map(
                "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES",
                "image/x-bil;bits=32",
                piece.bounds(area.min_x, north, cell),
                piece,
            )?;
            let heights = bytes.chunks_exact(4).map(|value| f32::from_le_bytes([value[0], value[1], value[2], value[3]])).collect();
            Ok((piece, heights))
        })
        .collect::<crate::Result<_>>()?;
    for (piece, heights) in downloaded {
        for row in 0..piece.height {
            for column in 0..piece.width {
                let Some(&height) = heights.get((row * piece.width + column) as usize) else {
                    continue;
                };
                if height > NO_DATA_BELOW {
                    let x = area.min_x + ((piece.left + column) as f64 + 0.5) * cell;
                    let y = north - ((piece.top + row) as f64 + 0.5) * cell;
                    terrain.set(x, y, height as f64);
                }
            }
        }
    }
    terrain.fill_holes(0.0);
    Ok(terrain)
}

pub fn aerial_photo(area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
    let side = ((area.max_x - area.min_x) / meters_per_pixel).round().clamp(1.0, MAX_PHOTO_SIDE) as u32;
    let meters_per_pixel = (area.max_x - area.min_x) / side as f64;
    let downloaded: Vec<(Piece, RgbImage)> = pieces(side, side)
        .into_par_iter()
        .map(|piece| -> crate::Result<(Piece, RgbImage)> {
            let jpeg = get_map("ORTHOIMAGERY.ORTHOPHOTOS", "image/jpeg", piece.bounds(area.min_x, area.max_y, meters_per_pixel), piece)?;
            Ok((piece, image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg)?.to_rgb8()))
        })
        .collect::<crate::Result<_>>()?;
    let mut photo = RgbImage::new(side, side);
    for (piece, image) in downloaded {
        imageops::replace(&mut photo, &image, piece.left as i64, piece.top as i64);
    }
    Ok(photo)
}

pub fn call(request: impl Fn() -> Result<Response<Body>, ureq::Error>) -> Result<Response<Body>, ureq::Error> {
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

fn features(layer: &str, properties: &str, count: Option<u32>, area: &Area) -> crate::Result<Vec<Value>> {
    let bbox = format!("{},{},{},{},urn:ogc:def:crs:EPSG::2154", area.min_x, area.min_y, area.max_x, area.max_y);
    let count = count.map(|count| count.to_string());
    let mut response = call(|| {
        let request = ureq::get(WFS)
            .query("SERVICE", "WFS")
            .query("VERSION", "2.0.0")
            .query("REQUEST", "GetFeature")
            .query("TYPENAMES", layer)
            .query("OUTPUTFORMAT", "application/json")
            .query("SRSNAME", LAMBERT_93)
            .query("BBOX", &bbox)
            .query("PROPERTYNAME", properties);
        match &count {
            Some(count) => request.query("COUNT", count),
            None => request,
        }
        .call()
    })?;
    let text = response.body_mut().with_config().limit(u64::MAX).read_to_string()?;
    let mut body: Value = serde_json::from_str(&text)?;
    match body["features"].take() {
        Value::Array(features) => Ok(features),
        _ => Err(format!("unexpected answer from the {layer} layer").into()),
    }
}

#[derive(Clone, Copy)]
struct Piece {
    left: u32,
    top: u32,
    width: u32,
    height: u32,
}

impl Piece {
    fn bounds(self, west: f64, north: f64, step: f64) -> [f64; 4] {
        [
            west + self.left as f64 * step,
            north - (self.top + self.height) as f64 * step,
            west + (self.left + self.width) as f64 * step,
            north - self.top as f64 * step,
        ]
    }
}

fn pieces(columns: u32, rows: u32) -> Vec<Piece> {
    let size = |side: u32| side.div_ceil(side.div_ceil(MAX_WMS_SIDE).max(1));
    let (width, height) = (size(columns), size(rows));
    (0..rows)
        .step_by(height as usize)
        .flat_map(|top| {
            (0..columns).step_by(width as usize).map(move |left| Piece {
                left,
                top,
                width: width.min(columns - left),
                height: height.min(rows - top),
            })
        })
        .collect()
}

fn get_map(layer: &str, format: &str, bounds: [f64; 4], piece: Piece) -> crate::Result<Vec<u8>> {
    let bbox = bounds.map(|value| value.to_string()).join(",");
    let (width, height) = (piece.width.to_string(), piece.height.to_string());
    let mut response = call(|| {
        ureq::get(WMS)
            .query("SERVICE", "WMS")
            .query("VERSION", "1.3.0")
            .query("REQUEST", "GetMap")
            .query("LAYERS", layer)
            .query("STYLES", "")
            .query("FORMAT", format)
            .query("CRS", LAMBERT_93)
            .query("BBOX", &bbox)
            .query("WIDTH", &width)
            .query("HEIGHT", &height)
            .call()
    })?;
    Ok(response.body_mut().with_config().limit(u64::MAX).read_to_vec()?)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn rings(geometry: &Value) -> Vec<Ring> {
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
        .map(|ring| ring.iter().filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?])).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_map_is_asked_in_pieces_the_service_accepts_that_cover_it_exactly_once() {
        let pieces = pieces(9000, 3000);

        assert!(pieces.iter().all(|piece| piece.width <= MAX_WMS_SIDE && piece.height <= MAX_WMS_SIDE));
        assert_eq!(pieces.iter().map(|piece| piece.width * piece.height).sum::<u32>(), 9000 * 3000);
        assert_eq!(pieces.len(), 3);
    }
}
