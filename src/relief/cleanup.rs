use super::Lamp;
use crate::grid::Grid;
use crate::scene::Area;
use rayon::prelude::*;

pub(super) fn clear_poles(surface: &mut Grid, buildings: &Grid, area: &Area) -> Vec<Lamp> {
    let step = surface.cell_size();
    let lines = [
        (1.0, 0.0),
        (0.0, 1.0),
        (1.0, 1.0),
        (1.0, -1.0),
        (2.0, 1.0),
        (1.0, 2.0),
        (2.0, -1.0),
        (1.0, -2.0),
    ];
    let along = |grid: &Grid, x: f64, y: f64, (dx, dy): (f64, f64), pick: fn(f64, f64) -> f64| {
        [-1.0, 0.0, 1.0]
            .iter()
            .map(|reach| grid.at(x + reach * dx * step, y + reach * dy * step))
            .fold(f64::NAN, pick)
    };
    let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
    let mut kept = vec![f64::NEG_INFINITY; cells.len()];
    for line in lines {
        let lows: Vec<f64> = cells
            .par_iter()
            .map(|&(x, y)| along(surface, x, y, line, f64::min))
            .collect();
        let mut eroded = Grid::new(area, step);
        for (&(x, y), low) in cells.iter().zip(lows) {
            eroded.set(x, y, low);
        }
        let opened: Vec<f64> = cells
            .par_iter()
            .map(|&(x, y)| along(&eroded, x, y, line, f64::max))
            .collect();
        for (best, value) in kept.iter_mut().zip(opened) {
            *best = best.max(value);
        }
    }
    let mut poles = Vec::new();
    for (&(x, y), opened) in cells.iter().zip(kept) {
        let z = surface.at(x, y);
        if buildings.at(x, y).is_nan() && opened < z {
            surface.set(x, y, opened);
            if (3.0..14.0).contains(&(z - opened)) {
                poles.push(Lamp {
                    x,
                    y,
                    ground: opened,
                    top: z,
                });
            }
        }
    }
    poles.sort_by(|a, b| (b.top - b.ground).total_cmp(&(a.top - a.ground)));
    let mut lamps: Vec<Lamp> = Vec::new();
    for pole in poles {
        if lamps
            .iter()
            .all(|lamp| (lamp.x - pole.x).hypot(lamp.y - pole.y) > 3.0)
        {
            lamps.push(pole);
        }
    }
    lamps
}

pub(super) fn cut_to_outlines(surface: &mut Grid, buildings: &Grid) {
    let step = surface.cell_size();
    let around = |x: f64, y: f64, reach: i32| {
        (-reach..=reach).flat_map(move |i| {
            (-reach..=reach).map(move |j| (x + i as f64 * step, y + j as f64 * step))
        })
    };
    let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
    let changes: Vec<(f64, f64, f64)> = cells
        .par_iter()
        .filter_map(|&(x, y)| {
            let z = surface.at(x, y);
            let building = buildings.at(x, y);
            if building.is_nan() {
                if around(x, y, 2).all(|(nx, ny)| buildings.at(nx, ny).is_nan()) {
                    return None;
                }
                let street = around(x, y, 3)
                    .filter(|&(nx, ny)| buildings.at(nx, ny).is_nan())
                    .map(|(nx, ny)| surface.at(nx, ny))
                    .fold(f64::NAN, f64::min);
                (z > street + 2.5).then_some((x, y, street))
            } else {
                let mut roof: Vec<f64> = around(x, y, 3)
                    .filter(|&(nx, ny)| buildings.at(nx, ny) == building)
                    .map(|(nx, ny)| surface.at(nx, ny))
                    .collect();
                roof.sort_by(f64::total_cmp);
                let typical = roof[roof.len() / 2];
                (z < typical - 2.5).then_some((x, y, typical))
            }
        })
        .collect();
    for (x, y, z) in changes {
        surface.set(x, y, z);
    }
}

#[cfg(test)]
mod tests {
    use crate::building::Building;
    use crate::relief::Relief;
    use crate::scene::{Area, LidarPoint};
    use image::{Rgb, RgbImage};

    #[test]
    fn a_roof_shifted_off_its_outline_is_cut_back_onto_it() {
        let area = Area::around(0.0, 0.0, 20.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let roof = x > -4.0 && x < 6.0 && y.abs() < 5.0;
                let (z, class) = if roof { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let outline = vec![vec![
            [-5.0, -5.0],
            [5.0, -5.0],
            [5.0, 5.0],
            [-5.0, 5.0],
            [-5.0, -5.0],
        ]];
        let buildings = [Building {
            rings: outline,
            ..Building::default()
        }];

        let relief = Relief::measure(&points, &photo, &buildings, &area);

        assert!(relief.surface.at(5.75, 0.25) < 0.1);
        assert!((relief.surface.at(-4.75, 0.25) - 10.0).abs() < 0.01);
    }

    #[test]
    fn a_lamp_post_vanishes_from_the_surface_while_a_kiosk_and_a_thin_garden_wall_stay() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                let kiosk = (x - 4.0).abs() < 1.5 && (y - 4.0).abs() < 1.5;
                let garden_wall = (y - 3.125).abs() < 0.01 && x > -8.0 && x < 2.0;
                let (z, class) = if kiosk {
                    (3.0, 6)
                } else if garden_wall {
                    (0.8, 64)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        points.push(LidarPoint {
            position: [-4.1, -4.1, 8.0],
            class: 1,
        });

        let relief = Relief::measure(&points, &photo, &[], &area);

        assert!(relief.surface.at(-4.1, -4.1) < 0.1);
        assert!((relief.surface.at(4.0, 4.0) - 3.0).abs() < 0.01);
        assert!((relief.surface.at(-3.0, 3.1) - 0.8).abs() < 0.01);
        assert_eq!(relief.lamps.len(), 1);
        assert!((relief.lamps[0].top - 8.0).abs() < 0.01 && relief.lamps[0].x < -3.5);
    }
}
