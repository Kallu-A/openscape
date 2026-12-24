use crate::buildings::{Building, Kind, Material};
use crate::country::{Cover, Railway, Street, Vegetation};
use crate::geo::area::Area;
use crate::geo::geometry::Ring;
use crate::net::http::get;
use serde_json::Value;
use std::sync::{Arc, Mutex};

const OVERPASS: &str = "https://overpass-api.de/api/interpreter";
const LANE_WIDTH: f64 = 3.25;
const EVERYTHING: &str = concat!(
    r#"way["building"];relation["building"]["type"="multipolygon"];"#,
    r#"way["natural"="water"];relation["natural"="water"];way["waterway"="riverbank"];"#,
    r#"way["landuse"="forest"];relation["landuse"="forest"];way["natural"~"^(wood|scrub|heath)$"];relation["natural"="wood"];"#,
    r#"way["highway"]["name"];"#,
    r#"way["railway"~"^(rail|tram|light_rail|narrow_gauge)$"];"#,
);

static LAST_ANSWER: Mutex<Option<(String, Arc<Vec<Value>>)>> = Mutex::new(None);

pub type Project<'a> = &'a dyn Fn(f64, f64) -> [f64; 2];

pub struct Degrees {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

pub fn degrees_around(area: &Area, to_wgs84: Project, margin: f64) -> Degrees {
    let corners = [
        to_wgs84(area.min_x, area.min_y),
        to_wgs84(area.max_x, area.min_y),
        to_wgs84(area.max_x, area.max_y),
        to_wgs84(area.min_x, area.max_y),
    ];
    let latitudes = corners.map(|[latitude, _]| latitude);
    let longitudes = corners.map(|[_, longitude]| longitude);
    Degrees {
        south: latitudes.iter().copied().fold(f64::INFINITY, f64::min) - margin,
        west: longitudes.iter().copied().fold(f64::INFINITY, f64::min) - margin,
        north: latitudes.iter().copied().fold(f64::NEG_INFINITY, f64::max) + margin,
        east: longitudes.iter().copied().fold(f64::NEG_INFINITY, f64::max) + margin,
    }
}

pub fn buildings(bounds: &Degrees, project: Project) -> crate::Result<Vec<Building>> {
    Ok(everything(bounds)?
        .iter()
        .filter(|element| is_building(element))
        .filter_map(|element| building_from(element, project))
        .collect())
}

pub fn water(bounds: &Degrees, project: Project) -> crate::Result<Vec<Vec<Ring>>> {
    Ok(everything(bounds)?
        .iter()
        .filter(|element| is_water(element))
        .map(|element| rings(element, project))
        .filter(|rings| !rings.is_empty())
        .collect())
}

pub fn vegetation(bounds: &Degrees, project: Project) -> crate::Result<Vec<Vegetation>> {
    Ok(everything(bounds)?
        .iter()
        .filter(|element| is_vegetation(element))
        .map(|element| Vegetation {
            cover: cover_of(&element["tags"]),
            rings: rings(element, project),
        })
        .filter(|vegetation| !vegetation.rings.is_empty())
        .collect())
}

pub fn streets(bounds: &Degrees, project: Project) -> crate::Result<Vec<Street>> {
    Ok(everything(bounds)?
        .iter()
        .filter(|element| is_named_street(element))
        .filter_map(|element| street_from(element, project))
        .collect())
}

pub fn railways(bounds: &Degrees, project: Project) -> crate::Result<Vec<Railway>> {
    Ok(everything(bounds)?
        .iter()
        .filter(|element| is_railway(element))
        .filter_map(|element| railway_from(element, project))
        .collect())
}

fn everything(bounds: &Degrees) -> crate::Result<Arc<Vec<Value>>> {
    let data = format!(
        "[out:json][timeout:180][bbox:{},{},{},{}];({EVERYTHING});out geom;",
        bounds.south, bounds.west, bounds.north, bounds.east
    );
    let mut last = LAST_ANSWER.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((asked, elements)) = last.as_ref()
        && *asked == data
    {
        return Ok(Arc::clone(elements));
    }
    let mut answer: Value = serde_json::from_slice(&get(OVERPASS, &[("data", data.as_str())])?)?;
    let Value::Array(elements) = answer["elements"].take() else {
        return Err("unexpected answer from OpenStreetMap (Overpass)".into());
    };
    let elements = Arc::new(elements);
    *last = Some((data, Arc::clone(&elements)));
    Ok(elements)
}

fn tag<'a>(element: &'a Value, key: &str) -> Option<&'a str> {
    element["tags"][key].as_str()
}

fn is_way(element: &Value) -> bool {
    element["type"] == "way"
}

fn is_building(element: &Value) -> bool {
    tag(element, "building").is_some() && (is_way(element) || tag(element, "type") == Some("multipolygon"))
}

fn is_water(element: &Value) -> bool {
    tag(element, "natural") == Some("water") || (is_way(element) && tag(element, "waterway") == Some("riverbank"))
}

fn is_vegetation(element: &Value) -> bool {
    tag(element, "landuse") == Some("forest") || matches!(tag(element, "natural"), Some("wood" | "scrub" | "heath"))
}

fn is_named_street(element: &Value) -> bool {
    is_way(element) && tag(element, "highway").is_some() && tag(element, "name").is_some()
}

fn is_railway(element: &Value) -> bool {
    is_way(element) && matches!(tag(element, "railway"), Some("rail" | "tram" | "light_rail" | "narrow_gauge"))
}

fn building_from(element: &Value, project: Project) -> Option<Building> {
    let rings = rings(element, project);
    if rings.is_empty() {
        return None;
    }
    let tags = &element["tags"];
    let nature = text(&tags["building"]);
    let usage = ["amenity", "shop", "office", "tourism"]
        .iter()
        .map(|key| text(&tags[*key]))
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    Some(Building {
        rings,
        kind: kind_of(&nature, tags),
        floors: number(&tags["building:levels"]),
        height: number(&tags["height"]),
        material: material_of(&text(&tags["building:material"])),
        nature,
        usage,
        built: None,
    })
}

fn kind_of(nature: &str, tags: &Value) -> Kind {
    let worship = matches!(
        nature,
        "church" | "chapel" | "cathedral" | "mosque" | "synagogue" | "temple" | "religious" | "shrine"
    ) || tags["amenity"] == "place_of_worship";
    if worship {
        Kind::Worship
    } else if matches!(nature, "castle" | "tower" | "fort" | "ruins" | "monument") {
        Kind::Monument
    } else if matches!(
        nature,
        "shed" | "garage" | "garages" | "hut" | "carport" | "roof" | "cabin" | "kiosk" | "greenhouse"
    ) {
        Kind::Shed
    } else if matches!(
        nature,
        "industrial"
            | "warehouse"
            | "factory"
            | "manufacture"
            | "barn"
            | "farm_auxiliary"
            | "cowshed"
            | "stable"
            | "hangar"
            | "sports_hall"
    ) {
        Kind::Works
    } else if matches!(nature, "retail" | "commercial" | "supermarket" | "office")
        || !tags["shop"].is_null()
    {
        Kind::Shop
    } else {
        Kind::Home
    }
}

fn material_of(material: &str) -> Option<Material> {
    match material {
        "brick" => Some(Material::Brick),
        "stone" | "sandstone" | "limestone" | "granite" => Some(Material::Stone),
        "concrete" | "reinforced_concrete" => Some(Material::Concrete),
        "wood" | "timber_framing" => Some(Material::Wood),
        "plaster" => Some(Material::Render),
        _ => None,
    }
}

fn cover_of(tags: &Value) -> Cover {
    if matches!(tags["natural"].as_str(), Some("scrub" | "heath")) {
        Cover::Open
    } else if tags["leaf_type"] == "needleleaved" {
        Cover::Conifers
    } else {
        Cover::Trees
    }
}

fn street_from(element: &Value, project: Project) -> Option<Street> {
    let tags = &element["tags"];
    let name = text(&tags["name"]);
    if name.is_empty() || underground(tags) {
        return None;
    }
    let line = line(&element["geometry"], project);
    (line.len() >= 2).then(|| Street {
        name,
        line,
        width: number(&tags["width"])
            .or_else(|| number(&tags["lanes"]).map(|lanes| lanes * LANE_WIDTH)),
    })
}

fn railway_from(element: &Value, project: Project) -> Option<Railway> {
    let tags = &element["tags"];
    if underground(tags) {
        return None;
    }
    let nature = match tags["railway"].as_str()? {
        "tram" => "Tramway",
        "light_rail" => "Light rail",
        "narrow_gauge" => "Narrow gauge railway",
        _ => "Railway",
    };
    let line = line(&element["geometry"], project);
    (line.len() >= 2).then(|| Railway {
        nature: nature.to_string(),
        line,
    })
}

fn underground(tags: &Value) -> bool {
    let tunnel = tags["tunnel"].as_str().is_some_and(|tunnel| tunnel != "no");
    let below = tags["layer"]
        .as_str()
        .and_then(|layer| layer.parse::<i32>().ok())
        .is_some_and(|layer| layer < 0);
    tunnel || below
}

fn rings(element: &Value, project: Project) -> Vec<Ring> {
    let closed = |ring: &Ring| ring.len() >= 4 && ring.first() == ring.last();
    match element["type"].as_str() {
        Some("way") => Some(line(&element["geometry"], project))
            .into_iter()
            .filter(closed)
            .collect(),
        Some("relation") => {
            let members = element["members"].as_array().cloned().unwrap_or_default();
            let of_role = |role: &str| -> Vec<Ring> {
                members
                    .iter()
                    .filter(|member| member["type"] == "way" && member["role"] == role)
                    .map(|member| line(&member["geometry"], project))
                    .filter(closed)
                    .collect()
            };
            let outer = of_role("outer");
            if outer.is_empty() {
                return Vec::new();
            }
            outer.into_iter().chain(of_role("inner")).collect()
        }
        _ => Vec::new(),
    }
}

fn line(geometry: &Value, project: Project) -> Vec<[f64; 2]> {
    geometry
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|point| Some(project(point["lat"].as_f64()?, point["lon"].as_f64()?)))
        .collect()
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_str()?
        .trim()
        .trim_end_matches('m')
        .trim()
        .replace(',', ".")
        .parse()
        .ok()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_answer_holding_every_kind_is_sorted_back_into_buildings_water_woods_streets_and_railways() {
        let elements: Vec<Value> = serde_json::from_str(
            r#"[
                {"type":"way","tags":{"building":"yes"}},
                {"type":"relation","tags":{"building":"yes","type":"multipolygon"}},
                {"type":"way","tags":{"natural":"water"}},
                {"type":"way","tags":{"landuse":"forest"}},
                {"type":"way","tags":{"highway":"residential","name":"Rue du Rhone"}},
                {"type":"way","tags":{"highway":"service"}},
                {"type":"way","tags":{"railway":"tram"}},
                {"type":"way","tags":{"railway":"abandoned"}}
            ]"#,
        )
        .unwrap();
        let count = |keep: fn(&Value) -> bool| elements.iter().filter(|element| keep(element)).count();

        assert_eq!(count(is_building), 2);
        assert_eq!(count(is_water), 1);
        assert_eq!(count(is_vegetation), 1);
        assert_eq!(count(is_named_street), 1);
        assert_eq!(count(is_railway), 1);
    }

    fn flat(latitude: f64, longitude: f64) -> [f64; 2] {
        [longitude * 1000.0, latitude * 1000.0]
    }

    #[test]
    fn osm_tags_become_generic_kinds_materials_and_covers() {
        let tags = |text: &str| -> Value { serde_json::from_str(text).unwrap() };

        assert_eq!(kind_of("church", &tags("{}")), Kind::Worship);
        assert_eq!(kind_of("yes", &tags(r#"{"amenity":"place_of_worship"}"#)), Kind::Worship);
        assert_eq!(kind_of("garage", &tags("{}")), Kind::Shed);
        assert_eq!(kind_of("warehouse", &tags("{}")), Kind::Works);
        assert_eq!(kind_of("yes", &tags(r#"{"shop":"bakery"}"#)), Kind::Shop);
        assert_eq!(kind_of("apartments", &tags("{}")), Kind::Home);
        assert_eq!(material_of("brick"), Some(Material::Brick));
        assert_eq!(material_of("glass"), None);
        assert_eq!(cover_of(&tags(r#"{"leaf_type":"needleleaved"}"#)), Cover::Conifers);
        assert_eq!(cover_of(&tags(r#"{"natural":"scrub"}"#)), Cover::Open);
        assert_eq!(number(&Value::from("12.5 m")), Some(12.5));
        assert_eq!(number(&Value::from("3")), Some(3.0));
    }

    #[test]
    fn a_building_way_and_a_multipolygon_with_a_courtyard_keep_their_closed_rings() {
        let way: Value = serde_json::from_str(
            r#"{"type":"way","tags":{"building":"yes","building:levels":"4"},
                "geometry":[{"lat":1,"lon":1},{"lat":1,"lon":2},{"lat":2,"lon":2},{"lat":1,"lon":1}]}"#,
        )
        .unwrap();
        let relation: Value = serde_json::from_str(
            r#"{"type":"relation","tags":{"building":"yes","type":"multipolygon"},"members":[
                {"type":"way","role":"inner","geometry":[{"lat":2,"lon":2},{"lat":2,"lon":3},{"lat":3,"lon":3},{"lat":2,"lon":2}]},
                {"type":"way","role":"outer","geometry":[{"lat":0,"lon":0},{"lat":0,"lon":5},{"lat":5,"lon":5},{"lat":5,"lon":0},{"lat":0,"lon":0}]}]}"#,
        )
        .unwrap();
        let open: Value = serde_json::from_str(
            r#"{"type":"way","tags":{"building":"yes"},"geometry":[{"lat":1,"lon":1},{"lat":1,"lon":2},{"lat":2,"lon":2}]}"#,
        )
        .unwrap();

        let building = building_from(&way, &flat).unwrap();
        let courtyard = building_from(&relation, &flat).unwrap();

        assert_eq!(building.floors, Some(4.0));
        assert_eq!(building.rings[0][1], [2000.0, 1000.0]);
        assert_eq!(courtyard.rings.len(), 2);
        assert_eq!(courtyard.rings[0].len(), 5);
        assert!(building_from(&open, &flat).is_none());
    }
}
