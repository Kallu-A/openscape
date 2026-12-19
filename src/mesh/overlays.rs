use crate::country::{Railway, Street};
use crate::geometry::bounds;
use crate::relief::Relief;
use crate::scene::Area;

const USUAL_WIDTH: f64 = 5.0;

pub struct StreetLine {
    pub name: String,
    pub width: f32,
    pub points: Vec<[f32; 3]>,
}

pub struct RailLine {
    pub nature: String,
    pub points: Vec<[f32; 3]>,
}

pub struct WaterSurface {
    pub level: f32,
    pub rings: Vec<Vec<[f32; 2]>>,
}

pub fn street_lines(
    streets: &[Street],
    relief: &Relief,
    origin: [f64; 3],
    keep: &Area,
) -> Vec<StreetLine> {
    streets
        .iter()
        .filter(|street| belongs(&street.line, keep))
        .map(|street| StreetLine {
            name: street.name.clone(),
            width: street.width.unwrap_or(USUAL_WIDTH) as f32,
            points: on_ground(&street.line, relief, origin),
        })
        .collect()
}

pub fn rail_lines(
    railways: &[Railway],
    relief: &Relief,
    origin: [f64; 3],
    keep: &Area,
) -> Vec<RailLine> {
    railways
        .iter()
        .filter(|railway| belongs(&railway.line, keep))
        .map(|railway| RailLine {
            nature: railway.nature.clone(),
            points: on_ground(&railway.line, relief, origin),
        })
        .collect()
}

pub fn water_surfaces(relief: &Relief, origin: [f64; 3], keep: &Area) -> Vec<WaterSurface> {
    relief
        .waters
        .iter()
        .filter(|water| {
            let (low, high) = bounds(&water.rings);
            keep.contains((low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0)
        })
        .map(|water| WaterSurface {
            level: (water.level - origin[2]) as f32,
            rings: water
                .rings
                .iter()
                .map(|ring| {
                    ring.iter()
                        .map(|&[x, y]| [(x - origin[0]) as f32, (y - origin[1]) as f32])
                        .collect()
                })
                .collect(),
        })
        .collect()
}

fn belongs(line: &[[f64; 2]], keep: &Area) -> bool {
    line.first()
        .zip(line.last())
        .is_some_and(|(first, last)| {
            keep.contains((first[0] + last[0]) / 2.0, (first[1] + last[1]) / 2.0)
        })
}

fn on_ground(line: &[[f64; 2]], relief: &Relief, origin: [f64; 3]) -> Vec<[f32; 3]> {
    line.iter()
        .map(|&[x, y]| {
            let ground = relief.ground.at(x, y);
            let z = if ground.is_nan() { origin[2] } else { ground };
            [
                (x - origin[0]) as f32,
                (y - origin[1]) as f32,
                (z - origin[2]) as f32,
            ]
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

    #[test]
    fn a_pond_is_kept_once_at_its_own_level_for_the_viewer_to_draw() {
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
        let mut relief = Relief::measure(&points, &RgbImage::new(4, 4), &[], &area);
        let pond = vec![vec![[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0], [2.0, 2.0]]];
        relief.lay_water(&[pond]);
        let east = Area {
            min_x: 0.0,
            ..Area::EVERYWHERE
        };
        let west = Area {
            max_x: 0.0,
            ..Area::EVERYWHERE
        };

        let kept = water_surfaces(&relief, [0.0, 0.0, 90.0], &east);

        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].level, 10.0);
        assert_eq!(kept[0].rings[0].len(), 5);
        assert!(water_surfaces(&relief, [0.0, 0.0, 90.0], &west).is_empty());
    }
}
