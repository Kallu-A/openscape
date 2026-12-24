use super::wfs::features;
use crate::country::Sale;
use crate::country::grids::lambert93::to_lambert93;
use crate::geo::area::Area;
use crate::net::http::get;
use rayon::prelude::*;
use serde_json::Value;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

const DVF: &str = "https://files.data.gouv.fr/geo-dvf/latest/csv";
const SALE_YEARS: u32 = 5;
const SMALLEST_HOME: f64 = 9.0;
const CHEAPEST: f64 = 500.0;
const DEAREST: f64 = 30_000.0;
const CITIES_IN_ARRONDISSEMENTS: [&str; 3] = ["75056", "69123", "13055"];
const SECONDS_PER_YEAR: u64 = 31_556_952;

pub fn sales(area: &Area) -> crate::Result<Vec<Sale>> {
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
                mutation.position = Some(to_lambert93(north, east));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn property_sales_keep_homes_sold_outright_with_their_price_per_square_meter() {
        let sales = sales_from(include_str!("../../../tests/fixtures/dvf/lyon_2e_2024.csv"));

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
}
