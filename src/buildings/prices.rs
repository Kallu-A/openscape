use crate::buildings::Building;
use crate::country::Sale;
use crate::geo::geometry::{Ring, bounds, encloses};

const REACH: f64 = 15.0;

#[derive(Clone, Copy)]
pub struct Price {
    pub per_square_meter: f64,
    pub sales: usize,
    pub first_year: u32,
    pub last_year: u32,
}

pub fn by_building(sales: &[Sale], buildings: &[Building]) -> Vec<Option<Price>> {
    let boxes: Vec<([f64; 2], [f64; 2])> = buildings.iter().map(|building| bounds(&building.rings)).collect();
    let mut found: Vec<Vec<&Sale>> = vec![Vec::new(); buildings.len()];
    for sale in sales {
        let [x, y] = sale.position;
        let near = |index: &usize, margin: f64| {
            let (low, high) = boxes[*index];
            (low[0] - margin..=high[0] + margin).contains(&x) && (low[1] - margin..=high[1] + margin).contains(&y)
        };
        let inside = (0..buildings.len()).find(|index| near(index, 0.0) && encloses(&buildings[*index].rings, x, y));
        let owner = inside.or_else(|| {
            (0..buildings.len())
                .filter(|index| near(index, REACH))
                .map(|index| (index, distance_to(&buildings[index].rings, [x, y])))
                .filter(|&(_, distance)| distance <= REACH)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(index, _)| index)
        });
        if let Some(index) = owner {
            found[index].push(sale);
        }
    }
    found
        .into_iter()
        .map(|sold| {
            if sold.is_empty() {
                return None;
            }
            let mut prices: Vec<f64> = sold.iter().map(|sale| sale.price_per_square_meter).collect();
            prices.sort_by(f64::total_cmp);
            Some(Price {
                per_square_meter: prices[prices.len() / 2],
                sales: sold.len(),
                first_year: sold.iter().map(|sale| sale.year).min().unwrap_or(0),
                last_year: sold.iter().map(|sale| sale.year).max().unwrap_or(0),
            })
        })
        .collect()
}

fn distance_to(rings: &[Ring], point: [f64; 2]) -> f64 {
    rings
        .iter()
        .flat_map(|ring| ring.windows(2))
        .map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            let share = if length > 0.0 {
                (((point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (from[0] + along[0] * share - point[0]).hypot(from[1] + along[1] * share - point[1])
        })
        .fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(west: f64, south: f64, side: f64) -> Building {
        Building {
            rings: vec![vec![
                [west, south],
                [west + side, south],
                [west + side, south + side],
                [west, south + side],
                [west, south],
            ]],
            ..Building::default()
        }
    }

    fn sale(x: f64, y: f64, price: f64, year: u32) -> Sale {
        Sale {
            position: [x, y],
            price_per_square_meter: price,
            year,
        }
    }

    #[test]
    fn each_sale_goes_to_the_building_it_stands_in_or_the_nearest_one_close_by() {
        let buildings = [square(0.0, 0.0, 10.0), square(50.0, 0.0, 10.0)];
        let sales = [
            sale(5.0, 5.0, 4000.0, 2022),
            sale(3.0, 7.0, 6000.0, 2024),
            sale(8.0, 2.0, 5000.0, 2023),
            sale(45.0, 5.0, 7000.0, 2025),
            sale(30.0, 40.0, 9000.0, 2025),
        ];

        let prices = by_building(&sales, &buildings);

        let first = prices[0].unwrap();
        let second = prices[1].unwrap();
        assert_eq!(first.per_square_meter, 5000.0);
        assert_eq!((first.sales, first.first_year, first.last_year), (3, 2022, 2024));
        assert_eq!((second.per_square_meter, second.sales), (7000.0, 1));
    }
}
