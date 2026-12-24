use super::wfs::rings;
use crate::country::{Facts, Record};
use crate::geo::area::Area;
use crate::net::http::get_unless_limited;
use rayon::prelude::*;
use serde_json::Value;

const BDNB: &str = "https://api.bdnb.io/v1/bdnb/donnees/batiment_groupe_complet/bbox";
const BDNB_FIELDS: &str = "batiment_groupe_id,annee_construction,classe_bilan_dpe,mat_mur_txt,mat_toit_txt,geom_groupe";
const BDNB_PAGE: usize = 10;
const BDNB_PAGES_AT_ONCE: usize = 8;
const BDNB_MOST_PAGES: usize = 800;

pub fn records(area: &Area) -> crate::Result<Vec<Record>> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn building_records_keep_their_year_energy_label_and_materials_and_drop_the_unknown() {
        let body: Value = serde_json::from_str(include_str!("../../../tests/fixtures/bdnb/lyon_2e.json")).unwrap();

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
}
