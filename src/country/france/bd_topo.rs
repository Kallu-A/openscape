use super::wfs::{rings, text};
use crate::buildings::{Building, Kind, Material};
use crate::country::{Cover, Railway, Street};
use serde_json::Value;

pub fn building_from(feature: &Value) -> Building {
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

pub fn street_from(feature: &Value) -> Option<Street> {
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

pub fn railway_from(feature: &Value) -> Option<Railway> {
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

pub fn cover_of(nature: &str) -> Cover {
    if matches!(nature, "Haie" | "Vigne" | "Lande ligneuse") {
        Cover::Open
    } else if nature.contains("conifères") {
        Cover::Conifers
    } else {
        Cover::Trees
    }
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
    fn a_bd_topo_answer_is_read_into_buildings_with_their_courtyards_floors_height_and_walls() {
        let body: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/ign/bd_topo_buildings.json"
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
            "../../../tests/fixtures/ign/bd_topo_roads.json"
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
            "../../../tests/fixtures/ign/bd_topo_railways.json"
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
    fn bd_topo_wall_codes_and_vegetation_natures_are_read_into_their_generic_kinds() {
        assert_eq!(material_of(4), Some(Material::Brick));
        assert_eq!(material_of(1), Some(Material::Stone));
        assert_eq!(material_of(0), None);
        assert_eq!(cover_of("Forêt fermée de conifères"), Cover::Conifers);
        assert_eq!(cover_of("Bois"), Cover::Trees);
        assert_eq!(cover_of("Haie"), Cover::Open);
    }
}
