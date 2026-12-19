use crate::country::Street;
use crate::relief::Relief;
use crate::scene::Area;

const USUAL_WIDTH: f64 = 5.0;

pub struct StreetLine {
    pub name: String,
    pub width: f32,
    pub points: Vec<[f32; 3]>,
}

pub fn street_lines(
    streets: &[Street],
    relief: &Relief,
    origin: [f64; 3],
    keep: &Area,
) -> Vec<StreetLine> {
    streets
        .iter()
        .filter(|street| {
            street
                .line
                .first()
                .zip(street.line.last())
                .is_some_and(|(first, last)| {
                    keep.contains((first[0] + last[0]) / 2.0, (first[1] + last[1]) / 2.0)
                })
        })
        .map(|street| StreetLine {
            name: street.name.clone(),
            width: street.width.unwrap_or(USUAL_WIDTH) as f32,
            points: street
                .line
                .iter()
                .map(|&[x, y]| {
                    let ground = relief.ground.at(x, y);
                    let z = if ground.is_nan() { origin[2] } else { ground };
                    [
                        (x - origin[0]) as f32,
                        (y - origin[1]) as f32,
                        (z - origin[2]) as f32,
                    ]
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::LidarPoint;
    use image::RgbImage;

    #[test]
    fn a_street_lies_on_the_ground_and_belongs_to_the_part_holding_its_middle() {
        let area = Area::around(0.0, 0.0, 20.0);
        let points: Vec<LidarPoint> = (0..80)
            .flat_map(|i| (0..80).map(move |j| (i, j)))
            .map(|(i, j)| LidarPoint {
                position: [
                    -20.0 + (i as f64 + 0.5) * 0.5,
                    -20.0 + (j as f64 + 0.5) * 0.5,
                    100.0,
                ],
                class: 2,
            })
            .collect();
        let relief = Relief::measure(&points, &RgbImage::new(4, 4), &[], &area);
        let street = Street {
            name: "Rue du Test".to_string(),
            line: vec![[-15.0, 2.0], [-5.0, 2.0]],
            width: None,
        };
        let west = Area {
            max_x: 0.0,
            ..Area::EVERYWHERE
        };
        let east = Area {
            min_x: 0.0,
            ..Area::EVERYWHERE
        };

        let kept = street_lines(std::slice::from_ref(&street), &relief, [0.0, 0.0, 90.0], &west);
        let elsewhere = street_lines(&[street], &relief, [0.0, 0.0, 90.0], &east);

        assert_eq!(kept.len(), 1);
        assert!(elsewhere.is_empty());
        assert_eq!(kept[0].points, [[-15.0, 2.0, 10.0], [-5.0, 2.0, 10.0]]);
        assert_eq!(kept[0].width, 5.0);
    }
}
