use super::{Country, Cover, Place, Railway, Street, Vegetation};
use crate::building::{Building, Kind, Material};
use crate::geometry::Ring;
use crate::grid::Grid;
use crate::http::get;
use crate::scene::{self, Area, LidarPoint};
use image::{ImageFormat, RgbImage, imageops};
use rayon::prelude::*;
use serde_json::Value;

const GEOCODER: &str = "https://data.geopf.fr/geocodage/search";
const WFS: &str = "https://data.geopf.fr/wfs/ows";
const WMS: &str = "https://data.geopf.fr/wms-r";
const LAMBERT_93: &str = "EPSG:2154";
const MAX_WMS_SIDE: u32 = 4000;
const MAX_PHOTO_SIDE: f64 = 12_000.0;
const NO_DATA_BELOW: f32 = -1000.0;

pub struct France;

impl Country for France {
    fn code(&self) -> &'static str {
        "fr"
    }

    fn coordinates(&self) -> &'static str {
        "Lambert-93 (EPSG:2154)"
    }

    fn credit(&self) -> &'static str {
        "IGN LiDAR HD, RGE ALTI, BD ORTHO and BD TOPO, Licence Ouverte 2.0"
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
        for url in &tiles {
            println!("reading {url}");
        }
        let read: Vec<Vec<LidarPoint>> = tiles
            .par_iter()
            .map(|url| scene::read_points(url, area))
            .collect::<crate::Result<_>>()?;
        Ok(read.into_iter().flatten().collect())
    }

    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        let pixels =
            |meters: f64, per_pixel: f64| (meters / per_pixel).round().clamp(1.0, MAX_PHOTO_SIDE) as u32;
        let width = pixels(area.max_x - area.min_x, meters_per_pixel);
        let meters_per_pixel = (area.max_x - area.min_x) / width as f64;
        let height = pixels(area.max_y - area.min_y, meters_per_pixel);
        let downloaded: Vec<(Piece, RgbImage)> = pieces(width, height)
            .into_par_iter()
            .map(|piece| -> crate::Result<(Piece, RgbImage)> {
                let bounds = piece.bounds(area.min_x, area.max_y, meters_per_pixel);
                let jpeg = get_map("ORTHOIMAGERY.ORTHOPHOTOS", "image/jpeg", bounds, piece)?;
                Ok((
                    piece,
                    image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg)?.to_rgb8(),
                ))
            })
            .collect::<crate::Result<_>>()?;
        let mut photo = RgbImage::new(width, height);
        for (piece, image) in downloaded {
            imageops::replace(&mut photo, &image, piece.left as i64, piece.top as i64);
        }
        Ok(photo)
    }

    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid> {
        let mut terrain = Grid::new(area, cell);
        let (columns, rows) = (terrain.columns() as u32, terrain.rows() as u32);
        let north = area.min_y + rows as f64 * cell;
        let downloaded: Vec<(Piece, Vec<f32>)> = pieces(columns, rows)
            .into_par_iter()
            .map(|piece| -> crate::Result<(Piece, Vec<f32>)> {
                let bounds = piece.bounds(area.min_x, north, cell);
                let bytes = get_map(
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
        let properties = "geometrie,nature,usage_1,construction_legere,nombre_d_etages,hauteur,materiaux_des_murs";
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

fn building_from(feature: &Value) -> Building {
    let properties = &feature["properties"];
    let nature = text(&properties["nature"]);
    let usage = text(&properties["usage_1"]);
    let light = properties["construction_legere"]
        .as_bool()
        .unwrap_or(false);
    let wall_code = properties["materiaux_des_murs"]
        .as_str()
        .and_then(|code| code.chars().next());
    Building {
        rings: rings(&feature["geometry"]),
        kind: kind_of(&nature, &usage, light),
        floors: properties["nombre_d_etages"].as_f64(),
        height: properties["hauteur"].as_f64(),
        material: wall_code
            .and_then(|digit| digit.to_digit(10))
            .and_then(material_of),
        nature,
        usage,
    }
}

fn street_from(feature: &Value) -> Option<Street> {
    let properties = &feature["properties"];
    let name = ["nom_voie_ban_gauche", "nom_voie_ban_droite", "nom_collaboratif_gauche"]
        .iter()
        .find_map(|field| properties[*field].as_str().filter(|name| !name.is_empty()))?;
    Some(Street {
        name: name.to_string(),
        line: line_above_ground(feature)?,
        width: properties["largeur_de_chaussee"].as_f64(),
    })
}

fn railway_from(feature: &Value) -> Option<Railway> {
    Some(Railway {
        nature: text(&feature["properties"]["nature"]),
        line: line_above_ground(feature)?,
    })
}

fn line_above_ground(feature: &Value) -> Option<Vec<[f64; 2]>> {
    let underground = feature["properties"]["position_par_rapport_au_sol"]
        .as_str()
        .is_some_and(|position| position.starts_with('-'));
    let line: Vec<[f64; 2]> = feature["geometry"]["coordinates"]
        .as_array()?
        .iter()
        .filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?]))
        .collect();
    (!underground && line.len() >= 2).then_some(line)
}

fn heights_from(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&value| f32::from_le_bytes(value))
        .collect()
}

fn kind_of(nature: &str, usage: &str, light: bool) -> Kind {
    let monument = matches!(
        nature,
        "Tour, donjon" | "Château" | "Arc de triomphe" | "Monument" | "Fort, blockhaus, casemate"
    );
    let works = nature == "Industriel, agricole ou commercial"
        || matches!(usage, "Industriel" | "Agricole" | "Sportif");
    if usage == "Religieux" || matches!(nature, "Eglise" | "Chapelle") {
        Kind::Worship
    } else if monument {
        Kind::Monument
    } else if light || usage == "Annexe" {
        Kind::Shed
    } else if works {
        Kind::Works
    } else if usage == "Commercial et services" {
        Kind::Shop
    } else {
        Kind::Home
    }
}

fn material_of(code: u32) -> Option<Material> {
    match code {
        1 | 2 => Some(Material::Stone),
        3 | 5 => Some(Material::Concrete),
        4 => Some(Material::Brick),
        6 => Some(Material::Wood),
        _ => None,
    }
}

fn cover_of(nature: &str) -> Cover {
    if matches!(nature, "Haie" | "Vigne" | "Lande ligneuse") {
        Cover::Open
    } else if nature.contains("conifères") {
        Cover::Conifers
    } else {
        Cover::Trees
    }
}

fn features(
    layer: &str,
    properties: &str,
    count: Option<u32>,
    area: &Area,
) -> crate::Result<Vec<Value>> {
    let bbox = format!(
        "{},{},{},{},urn:ogc:def:crs:EPSG::2154",
        area.min_x, area.min_y, area.max_x, area.max_y
    );
    let count = count.map(|count| count.to_string());
    let mut query = vec![
        ("SERVICE", "WFS"),
        ("VERSION", "2.0.0"),
        ("REQUEST", "GetFeature"),
        ("TYPENAMES", layer),
        ("OUTPUTFORMAT", "application/json"),
        ("SRSNAME", LAMBERT_93),
        ("BBOX", bbox.as_str()),
        ("PROPERTYNAME", properties),
    ];
    if let Some(count) = &count {
        query.push(("COUNT", count.as_str()));
    }
    let mut body: Value = serde_json::from_slice(&get(WFS, &query)?)?;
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
    get(
        WMS,
        &[
            ("SERVICE", "WMS"),
            ("VERSION", "1.3.0"),
            ("REQUEST", "GetMap"),
            ("LAYERS", layer),
            ("STYLES", ""),
            ("FORMAT", format),
            ("CRS", LAMBERT_93),
            ("BBOX", bbox.as_str()),
            ("WIDTH", width.as_str()),
            ("HEIGHT", height.as_str()),
        ],
    )
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn rings(geometry: &Value) -> Vec<Ring> {
    let polygons: Vec<&Value> = if geometry["type"] == "Polygon" {
        vec![&geometry["coordinates"]]
    } else {
        geometry["coordinates"]
            .as_array()
            .into_iter()
            .flatten()
            .collect()
    };
    polygons
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_array)
        .map(|ring| {
            ring.iter()
                .filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?]))
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_map_is_asked_in_pieces_the_service_accepts_that_cover_it_exactly_once() {
        let pieces = pieces(9000, 3000);

        assert!(
            pieces
                .iter()
                .all(|piece| piece.width <= MAX_WMS_SIDE && piece.height <= MAX_WMS_SIDE)
        );
        assert_eq!(
            pieces
                .iter()
                .map(|piece| piece.width * piece.height)
                .sum::<u32>(),
            9000 * 3000
        );
        assert_eq!(pieces.len(), 3);
    }

    #[test]
    fn bd_topo_buildings_are_read_as_churches_monuments_sheds_works_shops_or_homes() {
        assert_eq!(kind_of("Eglise", "Religieux", false), Kind::Worship);
        assert_eq!(kind_of("Château", "Résidentiel", false), Kind::Monument);
        assert_eq!(kind_of("Indifférenciée", "Résidentiel", true), Kind::Shed);
        assert_eq!(
            kind_of(
                "Industriel, agricole ou commercial",
                "Commercial et services",
                false
            ),
            Kind::Works
        );
        assert_eq!(
            kind_of("Indifférenciée", "Commercial et services", false),
            Kind::Shop
        );
        assert_eq!(kind_of("Indifférenciée", "Résidentiel", false), Kind::Home);
    }

    #[test]
    fn a_geocoder_answer_gives_the_address_label_and_its_lambert_93_position() {
        let body: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/ign/geocoder.json")).unwrap();

        let place = place_from(&body, "place bellecour lyon").unwrap();

        assert_eq!(place.label, "Place Bellecour 69002 Lyon");
        assert_eq!([place.x, place.y], [842_369.38, 6_519_206.21]);
        assert_eq!([place.latitude, place.longitude], [45.757_597, 4.831_662]);
    }

    #[test]
    fn an_address_the_geocoder_does_not_know_is_refused() {
        let body = serde_json::json!({ "type": "FeatureCollection", "features": [] });

        assert!(place_from(&body, "nowhere at all").is_err());
    }

    #[test]
    fn a_bd_topo_answer_is_read_into_buildings_with_their_courtyards_floors_height_and_walls() {
        let body: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/ign/bd_topo_buildings.json"
        ))
        .unwrap();

        let buildings: Vec<Building> = body["features"]
            .as_array()
            .unwrap()
            .iter()
            .map(building_from)
            .collect();

        let kinds: Vec<Kind> = buildings.iter().map(|building| building.kind).collect();
        assert_eq!(kinds, [Kind::Home, Kind::Home, Kind::Shop]);
        let rings: Vec<usize> = buildings
            .iter()
            .map(|building| building.rings.len())
            .collect();
        assert_eq!(rings, [2, 2, 1]);
        assert!(buildings.iter().flat_map(|building| &building.rings).all(|ring| {
            ring.len() >= 4
                && ring.first() == ring.last()
                && ring
                    .iter()
                    .all(|&[x, y]| (842_300.0..842_600.0).contains(&x) && (6_519_200.0..6_519_500.0).contains(&y))
        }));
        assert_eq!(buildings[0].floors, Some(6.0));
        assert_eq!(buildings[0].height, Some(23.0));
        assert_eq!(buildings[0].material, Some(Material::Stone));
        assert_eq!(buildings[2].material, None);
        assert_eq!(buildings[2].usage, "Commercial et services");
    }

    #[test]
    fn a_bd_topo_road_answer_keeps_the_named_streets_with_their_line_and_width() {
        let body: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/ign/bd_topo_roads.json"
        ))
        .unwrap();

        let streets: Vec<Street> = body["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(street_from)
            .collect();

        let names: Vec<&str> = streets.iter().map(|street| street.name.as_str()).collect();
        assert_eq!(
            names,
            ["Rue Emile Zola", "Place Bellecour", "Rue Emile Zola"]
        );
        assert_eq!(streets[1].width, Some(7.0));
        assert!(streets.iter().all(|street| street.line.len() >= 2));
    }

    #[test]
    fn a_bd_topo_railway_answer_keeps_the_tram_line_with_its_nature() {
        let body: Value = serde_json::from_str(include_str!(
            "../../tests/fixtures/ign/bd_topo_railways.json"
        ))
        .unwrap();

        let railways: Vec<Railway> = body["features"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(railway_from)
            .collect();

        assert_eq!(railways.len(), 1);
        assert_eq!(railways[0].nature, "Tramway");
        assert_eq!(railways[0].line.len(), 44);
    }

    #[test]
    fn a_street_in_a_tunnel_gets_no_name_on_the_ground() {
        let tunnel = serde_json::json!({
            "geometry": { "type": "LineString", "coordinates": [[0.0, 0.0], [10.0, 0.0]] },
            "properties": {
                "nom_voie_ban_gauche": "Tunnel de la Croix-Rousse",
                "position_par_rapport_au_sol": "-1",
            },
        });

        assert!(street_from(&tunnel).is_none());
    }

    #[test]
    fn a_terrain_model_answer_is_read_as_heights_in_meters() {
        let heights = heights_from(include_bytes!("../../tests/fixtures/ign/rge_alti.bil"));

        assert_eq!(heights.len(), 16);
        assert!(heights.iter().all(|height| (167.0..168.0).contains(height)));
    }

    #[test]
    fn bd_topo_wall_codes_and_vegetation_natures_are_read_into_their_generic_kinds() {
        assert_eq!(material_of(4), Some(Material::Brick));
        assert_eq!(material_of(1), Some(Material::Stone));
        assert_eq!(material_of(0), None);
        assert_eq!(cover_of("Forêt fermée de conifères"), Cover::Conifers);
        assert_eq!(cover_of("Bois"), Cover::Trees);
        assert_eq!(cover_of("Haie"), Cover::Open);
    }
}
