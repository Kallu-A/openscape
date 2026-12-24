mod bd_topo;
mod bdnb;
mod dvf;
mod grid;
mod wfs;

use super::shared::wms::{Piece, Service, plain};
use super::{Country, Place, Railway, Record, Sale, Street, Vegetation};
use crate::buildings::Building;
use crate::geo::area::Area;
use crate::geo::geometry::Ring;
use crate::geo::grid::Grid;
use crate::lidar;
use crate::lidar::LidarPoint;
use crate::net::http::get;
use bd_topo::{building_from, cover_of, railway_from, street_from};
use image::RgbImage;
use rayon::prelude::*;
use serde_json::Value;
use wfs::{features, rings, text};

const GEOCODER: &str = "https://data.geopf.fr/geocodage/search";
const LAMBERT_93: &str = "EPSG:2154";
const WMS: Service = Service {
    url: "https://data.geopf.fr/wms-r",
    crs: LAMBERT_93,
    max_side: 4000,
    north_first: false,
};
const NO_DATA_BELOW: f32 = -1000.0;
const ERAS: [(&str, &str); 3] = [
    ("1950-1965", "ORTHOIMAGERY.ORTHOPHOTOS.1950-1965"),
    ("1965-1980", "ORTHOIMAGERY.ORTHOPHOTOS.1965-1980"),
    ("1980-1995", "ORTHOIMAGERY.ORTHOPHOTOS.1980-1995"),
];

pub struct France;

pub fn country() -> Box<dyn Country> {
    Box::new(France)
}

impl Country for France {
    fn code(&self) -> &'static str {
        "fr"
    }

    fn name(&self) -> &'static str {
        "France"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["france"]
    }

    fn time_zone(&self) -> &'static str {
        "Europe/Paris"
    }

    fn coordinates(&self) -> &'static str {
        "Lambert-93 (EPSG:2154)"
    }

    fn credit(&self) -> &'static str {
        "IGN LiDAR HD, RGE ALTI, BD ORTHO and BD TOPO; DGFiP DVF property sales; CSTB BDNB building records; Licence Ouverte 2.0"
    }

    fn locate(&self, address: &str) -> crate::Result<Place> {
        let body: Value = serde_json::from_slice(&get(GEOCODER, &[("q", address), ("limit", "1")])?)?;
        place_from(&body, address)
    }

    fn lidar(&self, area: &Area) -> crate::Result<Vec<LidarPoint>> {
        let tiles: Vec<String> =
            features("IGNF_LIDAR-HD_METADONNEE:metadata", "url_npl", None, area)?
                .iter()
                .filter_map(|feature| feature["properties"]["url_npl"].as_str())
                .map(|url| url.replacen("http://", "https://", 1))
                .collect();
        let read: Vec<Vec<LidarPoint>> = tiles
            .par_iter()
            .map(|url| lidar::read_points(url, area))
            .collect::<crate::Result<_>>()?;
        Ok(read.into_iter().flatten().collect())
    }

    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        WMS.photo("ORTHOIMAGERY.ORTHOPHOTOS", area, meters_per_pixel)
    }

    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid> {
        let mut terrain = Grid::new(area, cell);
        let (columns, rows) = (terrain.columns() as u32, terrain.rows() as u32);
        let north = area.min_y + rows as f64 * cell;
        let downloaded: Vec<(Piece, Vec<f32>)> = WMS
            .pieces(columns, rows)
            .into_par_iter()
            .map(|piece| -> crate::Result<(Piece, Vec<f32>)> {
                let bounds = piece.bounds(area.min_x, north, cell);
                let bytes = WMS.get_map(
                    "ELEVATION.ELEVATIONGRIDCOVERAGE.HIGHRES",
                    "image/x-bil;bits=32",
                    bounds,
                    piece,
                )?;
                Ok((piece, heights_from(&bytes)))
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

    fn buildings(&self, area: &Area) -> crate::Result<Vec<Building>> {
        let properties = "geometrie,nature,usage_1,construction_legere,nombre_d_etages,hauteur,materiaux_des_murs,date_d_apparition";
        Ok(
            features("BDTOPO_V3:batiment", properties, Some(10_000), area)?
                .iter()
                .map(building_from)
                .collect(),
        )
    }

    fn water(&self, area: &Area) -> crate::Result<Vec<Vec<Ring>>> {
        Ok(features(
            "BDTOPO_V3:surface_hydrographique",
            "geometrie,position_par_rapport_au_sol",
            Some(1000),
            area,
        )?
        .iter()
        .filter(|feature| {
            feature["properties"]["position_par_rapport_au_sol"].as_str() == Some("0")
        })
        .map(|feature| rings(&feature["geometry"]))
        .collect())
    }

    fn vegetation(&self, area: &Area) -> crate::Result<Vec<Vegetation>> {
        Ok(features(
            "BDTOPO_V3:zone_de_vegetation",
            "geometrie,nature",
            Some(5000),
            area,
        )?
        .iter()
        .map(|feature| Vegetation {
            cover: cover_of(&text(&feature["properties"]["nature"])),
            rings: rings(&feature["geometry"]),
        })
        .collect())
    }

    fn streets(&self, area: &Area) -> crate::Result<Vec<Street>> {
        let properties = "geometrie,nom_voie_ban_gauche,nom_voie_ban_droite,nom_collaboratif_gauche,\
                          largeur_de_chaussee,position_par_rapport_au_sol";
        Ok(
            features("BDTOPO_V3:troncon_de_route", properties, Some(5000), area)?
                .iter()
                .filter_map(street_from)
                .collect(),
        )
    }

    fn old_photos(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<Vec<(String, RgbImage)>> {
        Ok(ERAS
            .par_iter()
            .filter_map(|&(era, layer)| {
                let photo = WMS.photo_as(layer, "image/png", area, meters_per_pixel).ok()?;
                (!plain(&photo)).then(|| (era.to_string(), photo))
            })
            .collect())
    }

    fn records(&self, area: &Area) -> crate::Result<Vec<Record>> {
        bdnb::records(area)
    }

    fn sales(&self, area: &Area) -> crate::Result<Vec<Sale>> {
        dvf::sales(area)
    }

    fn railways(&self, area: &Area) -> crate::Result<Vec<Railway>> {
        let properties = "geometrie,nature,position_par_rapport_au_sol";
        Ok(
            features("BDTOPO_V3:troncon_de_voie_ferree", properties, Some(2000), area)?
                .iter()
                .filter_map(railway_from)
                .collect(),
        )
    }
}

fn place_from(body: &Value, address: &str) -> crate::Result<Place> {
    let properties = &body["features"][0]["properties"];
    let degrees = &body["features"][0]["geometry"]["coordinates"];
    let not_found = || format!("no French address matches \"{address}\"");
    Ok(Place {
        label: properties["label"]
            .as_str()
            .ok_or_else(not_found)?
            .to_string(),
        x: properties["x"].as_f64().ok_or_else(not_found)?,
        y: properties["y"].as_f64().ok_or_else(not_found)?,
        latitude: degrees[1].as_f64().ok_or_else(not_found)?,
        longitude: degrees[0].as_f64().ok_or_else(not_found)?,
    })
}

fn heights_from(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&value| f32::from_le_bytes(value))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::grid::to_lambert93;

    #[test]
    fn a_geocoder_answer_gives_the_address_label_and_its_lambert_93_position() {
        let body: Value =
            serde_json::from_str(include_str!("fixtures/ign/geocoder.json")).unwrap();

        let place = place_from(&body, "place bellecour lyon").unwrap();

        assert_eq!(place.label, "Place Bellecour 69002 Lyon");
        assert_eq!([place.x, place.y], [842_369.38, 6_519_206.21]);
        assert_eq!([place.latitude, place.longitude], [45.757_597, 4.831_662]);
        let [x, y] = to_lambert93(place.latitude, place.longitude);
        assert!((x - place.x).abs() < 0.05 && (y - place.y).abs() < 0.05, "{x}, {y}");
    }

    #[test]
    fn an_address_the_geocoder_does_not_know_is_refused() {
        let body = serde_json::json!({ "type": "FeatureCollection", "features": [] });

        assert!(place_from(&body, "nowhere at all").is_err());
    }

    #[test]
    fn an_old_photo_with_nothing_on_it_is_left_out() {
        let empty = RgbImage::from_pixel(40, 40, image::Rgb([255, 255, 255]));
        let streets = RgbImage::from_fn(40, 40, |x, _| image::Rgb([(x * 6) as u8; 3]));

        assert!(plain(&empty));
        assert!(!plain(&streets));
    }

    #[test]
    fn a_terrain_model_answer_is_read_as_heights_in_meters() {
        let heights = heights_from(include_bytes!("fixtures/ign/rge_alti.bil"));

        assert_eq!(heights.len(), 16);
        assert!(heights.iter().all(|height| (167.0..168.0).contains(height)));
    }

}
