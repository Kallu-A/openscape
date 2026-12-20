use super::{Cover, Railway, Street, Vegetation};
use crate::building::{Building, Kind, Material};
use crate::geometry::Ring;
use crate::http::get;
use serde_json::Value;

const OVERPASS: &str = "https://overpass-api.de/api/interpreter";
const LANE_WIDTH: f64 = 3.25;

pub type Project<'a> = &'a dyn Fn(f64, f64) -> [f64; 2];

pub struct Degrees {
    pub south: f64,
    pub west: f64,
    pub north: f64,
    pub east: f64,
}

pub fn buildings(bounds: &Degrees, project: Project) -> crate::Result<Vec<Building>> {
    Ok(query(
        bounds,
        r#"way["building"];relation["building"]["type"="multipolygon"];"#,
    )?
    .iter()
    .filter_map(|element| building_from(element, project))
    .collect())
}

pub fn water(bounds: &Degrees, project: Project) -> crate::Result<Vec<Vec<Ring>>> {
    Ok(query(
        bounds,
        r#"way["natural"="water"];relation["natural"="water"];way["waterway"="riverbank"];"#,
    )?
    .iter()
    .map(|element| rings(element, project))
    .filter(|rings| !rings.is_empty())
    .collect())
}

pub fn vegetation(bounds: &Degrees, project: Project) -> crate::Result<Vec<Vegetation>> {
    Ok(query(
        bounds,
        r#"way["landuse"="forest"];relation["landuse"="forest"];way["natural"~"^(wood|scrub|heath)$"];relation["natural"="wood"];"#,
    )?
    .iter()
    .map(|element| Vegetation {
        cover: cover_of(&element["tags"]),
        rings: rings(element, project),
    })
    .filter(|vegetation| !vegetation.rings.is_empty())
    .collect())
}

pub fn streets(bounds: &Degrees, project: Project) -> crate::Result<Vec<Street>> {
    Ok(query(bounds, r#"way["highway"]["name"];"#)?
        .iter()
        .filter_map(|element| street_from(element, project))
        .collect())
}

pub fn railways(bounds: &Degrees, project: Project) -> crate::Result<Vec<Railway>> {
    Ok(query(
        bounds,
        r#"way["railway"~"^(rail|tram|light_rail|narrow_gauge)$"];"#,
    )?
    .iter()
    .filter_map(|element| railway_from(element, project))
    .collect())
}

fn query(bounds: &Degrees, statements: &str) -> crate::Result<Vec<Value>> {
    let data = format!(
        "[out:json][timeout:120][bbox:{},{},{},{}];({statements});out geom;",
        bounds.south, bounds.west, bounds.north, bounds.east
    );
    let mut answer: Value = serde_json::from_slice(&get(OVERPASS, &[("data", data.as_str())])?)?;
    match answer["elements"].take() {
        Value::Array(elements) => Ok(elements),
        _ => Err("unexpected answer from OpenStreetMap (Overpass)".into()),
    }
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
