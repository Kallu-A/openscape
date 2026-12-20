use super::wms::{Piece, Service};
use super::{Country, Cover, Facts, Place, Railway, Record, Sale, Street, Vegetation};
use crate::building::{Building, Kind, Material};
use crate::geometry::Ring;
use crate::grid::Grid;
use crate::http::{get, get_unless_limited};
use crate::scene::{self, Area, LidarPoint};
use image::RgbImage;
use rayon::prelude::*;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

const GEOCODER: &str = "https://data.geopf.fr/geocodage/search";
const WFS: &str = "https://data.geopf.fr/wfs/ows";
const LAMBERT_93: &str = "EPSG:2154";
const WMS: Service = Service {
    url: "https://data.geopf.fr/wms-r",
    crs: LAMBERT_93,
    max_side: 4000,
};
const NO_DATA_BELOW: f32 = -1000.0;
const DVF: &str = "https://files.data.gouv.fr/geo-dvf/latest/csv";
const SALE_YEARS: u32 = 5;
const SMALLEST_HOME: f64 = 9.0;
const CHEAPEST: f64 = 500.0;
const DEAREST: f64 = 30_000.0;
const CITIES_IN_ARRONDISSEMENTS: [&str; 3] = ["75056", "69123", "13055"];
const SECONDS_PER_YEAR: u64 = 31_556_952;
const BDNB: &str = "https://api.bdnb.io/v1/bdnb/donnees/batiment_groupe_complet/bbox";
const BDNB_FIELDS: &str = "batiment_groupe_id,annee_construction,classe_bilan_dpe,mat_mur_txt,mat_toit_txt,geom_groupe";
const BDNB_PAGE: usize = 10;
const BDNB_PAGES_AT_ONCE: usize = 8;
const BDNB_MOST_PAGES: usize = 800;
const ERAS: [(&str, &str); 3] = [
    ("1950-1965", "ORTHOIMAGERY.ORTHOPHOTOS.1950-1965"),
    ("1965-1980", "ORTHOIMAGERY.ORTHOPHOTOS.1965-1980"),
    ("1980-1995", "ORTHOIMAGERY.ORTHOPHOTOS.1980-1995"),
];

pub struct France;

impl Country for France {
    fn code(&self) -> &'static str {
        "fr"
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
            .map(|url| scene::read_points(url, area))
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
        let [west, south, east, north] = [area.min_x, area.min_y, area.max_x, area.max_y].map(|value| value.round().to_string());
        let limit = BDNB_PAGE.to_string();
        let page = |index: usize| -> crate::Result<(usize, Vec<Record>)> {
            let offset = (index * BDNB_PAGE).to_string();
            let body: Value = serde_json::from_slice(&get_unless_limited(
                BDNB,
                &[
                    ("xmin", west.as_str()),
                    ("ymin", south.as_str()),
                    ("xmax", east.as_str()),
                    ("ymax", north.as_str()),
                    ("select", BDNB_FIELDS),
                    ("order", "batiment_groupe_id"),
                    ("limit", limit.as_str()),
                    ("offset", offset.as_str()),
                ],
            )?)?;
            Ok((body.as_array().map_or(0, Vec::len), records_from(&body)))
        };
        let mut records = Vec::new();
        let mut first = 0;
        while first < BDNB_MOST_PAGES {
            let pages: Vec<(usize, Vec<Record>)> = (first..first + BDNB_PAGES_AT_ONCE)
                .into_par_iter()
                .map(page)
                .collect::<crate::Result<_>>()?;
            let full = pages.iter().all(|(rows, _)| *rows == BDNB_PAGE);
            records.extend(pages.into_iter().flat_map(|(_, found)| found));
            if !full {
                break;
            }
            first += BDNB_PAGES_AT_ONCE;
        }
        Ok(records)
    }

    fn sales(&self, area: &Area) -> crate::Result<Vec<Sale>> {
        let code_of = |feature: &Value| feature["properties"]["code_insee"].as_str().map(str::to_string);
        let mut codes: Vec<String> = features("BDTOPO_V3:arrondissement_municipal", "code_insee", Some(100), area)?
            .iter()
            .filter_map(code_of)
            .collect();
        codes.extend(
            features("BDTOPO_V3:commune", "code_insee", Some(100), area)?
                .iter()
                .filter_map(code_of)
                .filter(|code| !CITIES_IN_ARRONDISSEMENTS.contains(&code.as_str())),
        );
        codes.sort();
        codes.dedup();
        let this_year = (SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs())
            / SECONDS_PER_YEAR
            + 1970) as u32;
        let files: Vec<(String, u32)> = codes
            .iter()
            .flat_map(|code| (this_year - SALE_YEARS..this_year).map(move |year| (code.clone(), year)))
            .collect();
        Ok(files
            .par_iter()
            .filter_map(|(code, year)| {
                let department = if code.starts_with("97") { code.get(..3)? } else { code.get(..2)? };
                let csv = get(&format!("{DVF}/{year}/communes/{department}/{code}.csv"), &[]).ok()?;
                Some(sales_from(&String::from_utf8_lossy(&csv)))
            })
            .flatten()
            .filter(|sale| area.contains(sale.position[0], sale.position[1]))
            .collect())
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

fn lambert_93(latitude: f64, longitude: f64) -> [f64; 2] {
    let e = 0.081_819_191_042_815_8;
    let n = 0.725_607_765_053_267;
    let c = 11_754_255.426_096;
    let phi = latitude.to_radians();
    let isometric = ((std::f64::consts::FRAC_PI_4 + phi / 2.0).tan()
        * ((1.0 - e * phi.sin()) / (1.0 + e * phi.sin())).powf(e / 2.0))
    .ln();
    let radius = c * (-n * isometric).exp();
    let gamma = n * (longitude - 3.0).to_radians();
    [
        700_000.0 + radius * gamma.sin(),
        12_655_612.049_876 - radius * gamma.cos(),
    ]
}

fn plain(photo: &RgbImage) -> bool {
    let shades: Vec<u8> = photo
        .pixels()
        .step_by(97)
        .map(|pixel| ((pixel[0] as u16 + pixel[1] as u16 + pixel[2] as u16) / 3) as u8)
        .collect();
    let lowest = shades.iter().copied().min().unwrap_or(0);
    let highest = shades.iter().copied().max().unwrap_or(0);
    highest - lowest < 8
}

fn records_from(body: &Value) -> Vec<Record> {
    body.as_array()
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let known = |field: &str| {
                row[field]
                    .as_str()
                    .filter(|text| !text.is_empty() && *text != "INDETERMINE")
                    .map(str::to_string)
            };
            let facts = Facts {
                built: row["annee_construction"].as_u64().map(|year| year as u32),
                energy: row["classe_bilan_dpe"]
                    .as_str()
                    .and_then(|class| class.chars().next())
                    .filter(|class| ('A'..='G').contains(class)),
                walls: known("mat_mur_txt"),
                roof: known("mat_toit_txt"),
            };
            let empty = facts.built.is_none() && facts.energy.is_none() && facts.walls.is_none() && facts.roof.is_none();
            let outline = rings(&row["geom_groupe"]);
            (!empty && !outline.is_empty()).then_some(Record { outline, facts })
        })
        .collect()
}

struct Mutation {
    sale: bool,
    commercial: bool,
    value: Option<f64>,
    surface: f64,
    position: Option<[f64; 2]>,
    year: u32,
}

fn sales_from(csv: &str) -> Vec<Sale> {
    let mut lines = csv.lines();
    let Some(header) = lines.next() else {
        return Vec::new();
    };
    let names = csv_fields(header);
    let column = |name: &str| names.iter().position(|field| field == name);
    let (
        Some(id),
        Some(date),
        Some(nature),
        Some(value),
        Some(kind),
        Some(surface),
        Some(longitude),
        Some(latitude),
    ) = (
        column("id_mutation"),
        column("date_mutation"),
        column("nature_mutation"),
        column("valeur_fonciere"),
        column("type_local"),
        column("surface_reelle_bati"),
        column("longitude"),
        column("latitude"),
    )
    else {
        return Vec::new();
    };
    let mut mutations: HashMap<String, Mutation> = HashMap::new();
    for line in lines {
        let row = csv_fields(line);
        let at = |index: usize| row.get(index).map(String::as_str).unwrap_or_default();
        let mutation = mutations.entry(at(id).to_string()).or_insert_with(|| Mutation {
            sale: true,
            commercial: false,
            value: None,
            surface: 0.0,
            position: None,
            year: at(date).get(..4).and_then(|year| year.parse().ok()).unwrap_or(0),
        });
        if at(nature) != "Vente" {
            mutation.sale = false;
        }
        if let Ok(price) = at(value).parse::<f64>() {
            mutation.value = Some(price);
        }
        if at(kind).starts_with("Local industriel") {
            mutation.commercial = true;
        }
        if matches!(at(kind), "Appartement" | "Maison")
            && let Ok(home) = at(surface).parse::<f64>()
        {
            mutation.surface += home;
            if mutation.position.is_none()
                && let (Ok(east), Ok(north)) = (at(longitude).parse::<f64>(), at(latitude).parse::<f64>())
            {
                mutation.position = Some(lambert_93(north, east));
            }
        }
    }
    mutations
        .into_values()
        .filter_map(|mutation| {
            let (value, position) = (mutation.value?, mutation.position?);
            if !mutation.sale || mutation.commercial || mutation.surface < SMALLEST_HOME {
                return None;
            }
            let price = value / mutation.surface;
            (CHEAPEST..=DEAREST).contains(&price).then_some(Sale {
                position,
                price_per_square_meter: price,
                year: mutation.year,
            })
        })
        .collect()
}

fn csv_fields(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut quoted = false;
    for character in line.chars() {
        match character {
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(String::new()),
            _ => {
                if let Some(field) = fields.last_mut() {
                    field.push(character);
                }
            }
        }
    }
    fields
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
        built: properties["date_d_apparition"]
            .as_str()
            .and_then(|date| date.get(..4))
            .and_then(|year| year.parse().ok()),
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
        let [x, y] = lambert_93(place.latitude, place.longitude);
        assert!((x - place.x).abs() < 0.05 && (y - place.y).abs() < 0.05, "{x}, {y}");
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
    fn property_sales_keep_homes_sold_outright_with_their_price_per_square_meter() {
        let sales = sales_from(include_str!("../../tests/fixtures/dvf/lyon_2e_2024.csv"));

        let mut prices: Vec<f64> = sales.iter().map(|sale| sale.price_per_square_meter).collect();
        prices.sort_by(f64::total_cmp);
        assert_eq!(sales.len(), 21);
        assert!((prices[10] - 5777.0).abs() < 1.0, "median {}", prices[10]);
        assert!(sales.iter().all(|sale| sale.year == 2024));
        assert!(sales.iter().all(|sale| {
            (840_000.0..846_000.0).contains(&sale.position[0])
                && (6_515_000.0..6_522_000.0).contains(&sale.position[1])
        }));
        assert_eq!(csv_fields(r#"a,"b, c",,d"#), ["a", "b, c", "", "d"]);
    }

    #[test]
    fn a_building_keeps_the_year_it_appeared_and_none_when_bd_topo_does_not_know_it() {
        let dated: Value = serde_json::from_str(
            r#"{"geometry":{"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]]]},"properties":{"date_d_apparition":"1750-01-01Z"}}"#,
        )
        .unwrap();
        let undated: Value = serde_json::from_str(
            r#"{"geometry":{"type":"Polygon","coordinates":[[[0,0],[1,0],[1,1],[0,0]]]},"properties":{"date_d_apparition":null}}"#,
        )
        .unwrap();

        assert_eq!(building_from(&dated).built, Some(1750));
        assert_eq!(building_from(&undated).built, None);
    }

    #[test]
    fn building_records_keep_their_year_energy_label_and_materials_and_drop_the_unknown() {
        let body: Value = serde_json::from_str(include_str!("../../tests/fixtures/bdnb/lyon_2e.json")).unwrap();

        let records = records_from(&body);

        assert_eq!(records.len(), 9);
        let first = &records[0].facts;
        assert_eq!((first.built, first.energy), (Some(1840), Some('G')));
        assert_eq!((first.walls.as_deref(), first.roof.as_deref()), (Some("PIERRE"), Some("TUILES")));
        assert!(records.iter().all(|record| record.facts.walls.as_deref() != Some("INDETERMINE")));
        assert!(records.iter().any(|record| record.outline.len() == 2));
        let [x, y] = records[0].outline[0][0];
        assert!((842_200.0..842_500.0).contains(&x) && (6_519_000.0..6_519_400.0).contains(&y));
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
