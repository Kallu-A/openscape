use crate::buildings::Building;
use crate::country::{Facts, Record};
use crate::geo::geometry::{bounds, encloses};

const TOWARD_CENTER: f64 = 0.2;

pub fn by_building(records: &[Record], buildings: &[Building]) -> Vec<Option<Facts>> {
    let boxes: Vec<([f64; 2], [f64; 2])> = records.iter().map(|record| bounds(&record.outline)).collect();
    let holding = |[x, y]: [f64; 2]| {
        (0..records.len()).find(|&index| {
            let (low, high) = boxes[index];
            (low[0]..=high[0]).contains(&x) && (low[1]..=high[1]).contains(&y) && encloses(&records[index].outline, x, y)
        })
    };
    buildings
        .iter()
        .map(|building| {
            let outer = building.rings.first()?;
            let corners = &outer[..outer.len().saturating_sub(1)];
            if corners.is_empty() {
                return None;
            }
            let count = corners.len() as f64;
            let center = [
                corners.iter().map(|corner| corner[0]).sum::<f64>() / count,
                corners.iter().map(|corner| corner[1]).sum::<f64>() / count,
            ];
            let inward = corners.iter().map(|&[x, y]| {
                [x + (center[0] - x) * TOWARD_CENTER, y + (center[1] - y) * TOWARD_CENTER]
            });
            std::iter::once(center)
                .chain(inward)
                .find_map(holding)
                .map(|index| records[index].facts.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::geometry::Ring;

    fn square(west: f64, south: f64, side: f64) -> Ring {
        vec![
            [west, south],
            [west + side, south],
            [west + side, south + side],
            [west, south + side],
            [west, south],
        ]
    }

    fn built_in(year: u32, outline: Ring) -> Record {
        Record {
            outline: vec![outline],
            facts: Facts {
                built: Some(year),
                ..Facts::default()
            },
        }
    }

    fn building(outline: Ring) -> Building {
        Building {
            rings: vec![outline],
            ..Building::default()
        }
    }

    #[test]
    fn each_building_takes_the_facts_of_the_record_it_lies_in() {
        let records = [built_in(1880, square(0.0, 0.0, 30.0)), built_in(1975, square(100.0, 0.0, 20.0))];
        let buildings = [
            building(square(5.0, 5.0, 10.0)),
            building(square(90.0, 0.0, 20.0)),
            building(square(200.0, 200.0, 10.0)),
        ];

        let facts = by_building(&records, &buildings);

        assert_eq!(facts[0].as_ref().and_then(|facts| facts.built), Some(1880));
        assert_eq!(facts[1].as_ref().and_then(|facts| facts.built), Some(1975));
        assert!(facts[2].is_none());
    }
}
