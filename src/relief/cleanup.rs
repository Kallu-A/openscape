use super::Lamp;
use crate::geo::area::Area;
use crate::geo::grid::Grid;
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

const MAST_FOOTPRINT: f64 = 12.0;
const MAST_LIFT: f64 = 6.0;
const ABOVE_GROUND: f64 = 3.0;

pub(super) fn clear_masts(surface: &mut Grid, ground: &Grid, buildings: &Grid) {
    let (columns, rows, cell) = (surface.columns(), surface.rows(), surface.cell_size());
    let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
    let heights: Vec<f64> = cells.iter().map(|&(x, y)| surface.at(x, y)).collect();
    let raised: Vec<bool> = cells
        .iter()
        .zip(&heights)
        .map(|(&(x, y), &z)| buildings.at(x, y).is_nan() && z - ground.smooth_at(x, y) > ABOVE_GROUND)
        .collect();
    let largest = (MAST_FOOTPRINT / (cell * cell)) as usize;
    let mut seen = vec![false; cells.len()];
    let mut cleared = Vec::new();
    for start in 0..cells.len() {
        if !raised[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut blob = vec![start];
        let mut border = Vec::new();
        let mut on_the_edge = false;
        let mut next = 0;
        while next < blob.len() {
            let index = blob[next];
            let (row, column) = (index / columns, index % columns);
            on_the_edge |= row == 0 || column == 0 || row + 1 == rows || column + 1 == columns;
            let neighbors = [
                (row > 0).then(|| index - columns),
                (row + 1 < rows).then(|| index + columns),
                (column > 0).then(|| index - 1),
                (column + 1 < columns).then(|| index + 1),
            ];
            for neighbor in neighbors.into_iter().flatten() {
                if raised[neighbor] {
                    if !seen[neighbor] {
                        seen[neighbor] = true;
                        blob.push(neighbor);
                    }
                } else if !heights[neighbor].is_nan() {
                    border.push(heights[neighbor]);
                }
            }
            next += 1;
        }
        if blob.len() > largest || on_the_edge || border.is_empty() {
            continue;
        }
        border.sort_by(f64::total_cmp);
        let street = border[border.len() / 2];
        let top = blob.iter().map(|&index| heights[index]).fold(f64::NEG_INFINITY, f64::max);
        if top - street > MAST_LIFT {
            cleared.extend(blob.into_iter().map(|index| (index, street)));
        }
    }
    for (index, street) in cleared {
        let (x, y) = cells[index];
        surface.set(x, y, street);
    }
}

pub(super) fn distance_to_segment(point: [f64; 2], from: [f64; 2], to: [f64; 2]) -> f64 {
    let along = [to[0] - from[0], to[1] - from[1]];
    let length = along[0] * along[0] + along[1] * along[1];
    let share = if length > 0.0 {
        (((point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (from[0] + share * along[0] - point[0]).hypot(from[1] + share * along[1] - point[1])
}

const PARKED_ROW_AREA: f64 = 120.0;
const VEHICLE_WIDTH: f64 = 3.0;
const VEHICLE_EDGE_CELLS: usize = 2;

pub(super) fn clear_vehicles(
    surface: &mut Grid,
    loose: &Grid,
    buildings: &Grid,
    on_road: impl Fn(f64, f64) -> bool,
) {
    let (columns, rows) = (surface.columns(), surface.rows());
    let cell = surface.cell_size();
    let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
    let heights: Vec<f64> = cells.iter().map(|&(x, y)| surface.at(x, y)).collect();
    let candidate: Vec<bool> = cells
        .iter()
        .zip(&heights)
        .map(|(&(x, y), &z)| {
            let top = loose.at(x, y);
            buildings.at(x, y).is_nan() && !top.is_nan() && top >= z - 0.05 && on_road(x, y)
        })
        .collect();
    let neighbors = |index: usize| {
        let (row, column) = (index / columns, index % columns);
        [
            (row > 0).then(|| index - columns),
            (row + 1 < rows).then(|| index + columns),
            (column > 0).then(|| index - 1),
            (column + 1 < columns).then(|| index + 1),
        ]
        .into_iter()
        .flatten()
    };

    let mut seen = vec![false; cells.len()];
    let mut cleared = Vec::new();
    for start in 0..cells.len() {
        if !candidate[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut blob = vec![start];
        let mut next = 0;
        while next < blob.len() {
            for neighbor in neighbors(blob[next]) {
                if candidate[neighbor] && !seen[neighbor] {
                    seen[neighbor] = true;
                    blob.push(neighbor);
                }
            }
            next += 1;
        }
        let area = blob.len() as f64 * cell * cell;
        let span = |of: fn(usize, usize) -> usize| {
            let values = blob.iter().map(|&index| of(index, columns));
            (values.clone().max().unwrap_or(0) - values.min().unwrap_or(0) + 1) as f64 * cell
        };
        let (width, depth) = (span(|index, columns| index % columns), span(|index, columns| index / columns));
        let mut border: Vec<f64> = blob
            .iter()
            .flat_map(|&index| neighbors(index))
            .filter(|&neighbor| !candidate[neighbor])
            .map(|neighbor| heights[neighbor])
            .filter(|height| !height.is_nan())
            .collect();
        if border.is_empty() {
            continue;
        }
        border.sort_by(f64::total_cmp);
        let street = border[border.len() / 2];
        let lift = blob
            .iter()
            .map(|&index| heights[index])
            .fold(f64::NEG_INFINITY, f64::max)
            - street;
        let one_vehicle = area <= 30.0 && width.max(depth) <= 8.0 && area / (width * depth) >= 0.3;
        let parked_row = area <= PARKED_ROW_AREA && area / width.hypot(depth) <= VEHICLE_WIDTH;
        let vehicle = area >= 3.0 && (one_vehicle || parked_row) && (0.4..=3.5).contains(&lift);
        if !vehicle {
            continue;
        }
        let mut edge = blob.clone();
        for _ in 0..VEHICLE_EDGE_CELLS {
            edge = edge
                .iter()
                .flat_map(|&index| neighbors(index))
                .filter(|&neighbor| {
                    let (x, y) = cells[neighbor];
                    !seen[neighbor] && buildings.at(x, y).is_nan() && heights[neighbor] > street + 0.3
                })
                .collect();
            edge.sort_unstable();
            edge.dedup();
            for &index in &edge {
                seen[index] = true;
            }
            blob.extend(&edge);
        }
        cleared.extend(blob.into_iter().map(|index| (index, street)));
    }
    for (index, street) in cleared {
        let (x, y) = cells[index];
        surface.set(x, y, street);
    }
}

const SPILL_REACH: i32 = 4;
const SMALLEST_ANNEX_CELLS: usize = 8;
const ANNEX_SHARE_BEYOND_REACH: f64 = 0.3;
const REMNANT_REACH: i32 = 7;

pub(super) fn cut_to_outlines(surface: &mut Grid, ground: &Grid, buildings: &Grid) {
    let step = surface.cell_size();
    let around = |x: f64, y: f64, reach: i32| {
        (-reach..=reach).flat_map(move |i| {
            (-reach..=reach).map(move |j| (x + i as f64 * step, y + j as f64 * step))
        })
    };
    let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
    let near_outline = |x: f64, y: f64| around(x, y, SPILL_REACH).any(|(nx, ny)| !buildings.at(nx, ny).is_nan());
    let changes: Vec<(usize, f64)> = (0..cells.len())
        .into_par_iter()
        .filter_map(|index| {
            let (x, y) = cells[index];
            let z = surface.at(x, y);
            let building = buildings.at(x, y);
            if building.is_nan() {
                if !near_outline(x, y) {
                    return None;
                }
                let street = around(x, y, SPILL_REACH + 1)
                    .filter(|&(nx, ny)| buildings.at(nx, ny).is_nan())
                    .map(|(nx, ny)| surface.at(nx, ny))
                    .fold(f64::NAN, f64::min);
                (z > street + 2.5).then_some((index, street))
            } else {
                let mut roof: Vec<f64> = around(x, y, 3)
                    .filter(|&(nx, ny)| buildings.at(nx, ny) == building)
                    .map(|(nx, ny)| surface.at(nx, ny))
                    .collect();
                roof.sort_by(f64::total_cmp);
                let typical = roof[roof.len() / 2];
                (z < typical - 2.5).then_some((index, typical))
            }
        })
        .collect();

    let columns = surface.columns();
    let neighbors = |index: usize| {
        let (row, column) = (index / columns, index % columns);
        [
            (row > 0).then(|| index - columns),
            (index + columns < cells.len()).then(|| index + columns),
            (column > 0).then(|| index - 1),
            (column + 1 < columns).then(|| index + 1),
        ]
        .into_iter()
        .flatten()
    };
    let mut seen = vec![false; cells.len()];
    let mut unrecorded_part = vec![false; cells.len()];
    let mut remnant = vec![false; cells.len()];
    for &(start, _) in &changes {
        let (x, y) = cells[start];
        if seen[start] || !buildings.at(x, y).is_nan() {
            continue;
        }
        seen[start] = true;
        let mut part = vec![start];
        let mut next = 0;
        let mut beyond_reach = 0;
        while next < part.len() {
            let (x, y) = cells[part[next]];
            if !near_outline(x, y) {
                beyond_reach += 1;
            }
            for neighbor in neighbors(part[next]) {
                let (nx, ny) = cells[neighbor];
                if !seen[neighbor] && buildings.at(nx, ny).is_nan() && surface.at(nx, ny) - ground.smooth_at(nx, ny) > 2.5 {
                    seen[neighbor] = true;
                    part.push(neighbor);
                }
            }
            next += 1;
        }
        let annex = beyond_reach >= SMALLEST_ANNEX_CELLS
            && beyond_reach as f64 >= ANNEX_SHARE_BEYOND_REACH * part.len() as f64;
        for index in part {
            if annex {
                unrecorded_part[index] = true;
            } else {
                remnant[index] = true;
            }
        }
    }
    let remnants: Vec<(usize, f64)> = (0..cells.len())
        .filter(|&index| remnant[index])
        .filter_map(|index| {
            let (x, y) = cells[index];
            if near_outline(x, y) || !around(x, y, REMNANT_REACH).any(|(nx, ny)| !buildings.at(nx, ny).is_nan()) {
                return None;
            }
            let street = around(x, y, REMNANT_REACH + 1)
                .filter(|&(nx, ny)| buildings.at(nx, ny).is_nan() && surface.at(nx, ny) - ground.smooth_at(nx, ny) <= 2.5)
                .map(|(nx, ny)| surface.at(nx, ny))
                .fold(f64::NAN, f64::min);
            (!street.is_nan()).then_some((index, street))
        })
        .collect();
    for (index, z) in changes.into_iter().chain(remnants) {
        if !unrecorded_part[index] {
            let (x, y) = cells[index];
            surface.set(x, y, z);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::buildings::Building;
    use crate::country::Street;
    use crate::relief::Relief;
    use crate::geo::area::Area;
    use crate::lidar::LidarPoint;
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
    fn a_roof_spilling_a_meter_and_a_half_over_the_street_is_cut_back_onto_its_outline() {
        let area = Area::around(0.0, 0.0, 20.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let roof = x > -5.0 && x < 6.5 && y.abs() < 5.0;
                let (z, class) = if roof { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let buildings = [Building {
            rings: vec![vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0], [-5.0, -5.0]]],
            ..Building::default()
        }];

        let relief = Relief::measure(&points, &photo, &buildings, &area);

        assert!(relief.surface.at(5.75, 0.25) < 0.1);
        assert!(relief.surface.at(6.25, 0.25) < 0.1);
        assert!((relief.surface.at(4.75, 0.25) - 10.0).abs() < 0.01);
    }

    #[test]
    fn an_overhang_along_a_facade_is_cut_back_even_where_it_touches_something_further_out() {
        let area = Area::around(0.0, 0.0, 20.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let inside = x.abs() < 5.0 && y.abs() < 5.0;
                let overhang = (5.0..6.5).contains(&x) && y.abs() < 5.0;
                let sign = (6.5..8.0).contains(&x) && y.abs() < 0.5;
                let (z, class) = if inside {
                    (10.0, 6)
                } else if overhang || sign {
                    (9.0, 1)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let buildings = [Building {
            rings: vec![vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0], [-5.0, -5.0]]],
            ..Building::default()
        }];

        let relief = Relief::measure(&points, &photo, &buildings, &area);

        assert!(relief.surface.at(5.75, 3.25) < 0.1);
    }

    #[test]
    fn an_annex_the_outline_leaves_out_stays_whole_instead_of_being_cut_into_a_trench() {
        let area = Area::around(0.0, 0.0, 20.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x > -5.0 && x < 5.0 && y.abs() < 5.0 {
                    (10.0, 6)
                } else if (5.0..10.0).contains(&x) && y.abs() < 3.0 {
                    (6.0, 6)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }
        let buildings = [Building {
            rings: vec![vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0], [-5.0, -5.0]]],
            ..Building::default()
        }];

        let relief = Relief::measure(&points, &photo, &buildings, &area);

        assert!((relief.surface.at(5.75, 0.25) - 6.0).abs() < 0.01);
        assert!((relief.surface.at(9.25, 0.25) - 6.0).abs() < 0.01);
    }

    #[test]
    fn what_stands_under_a_tree_crown_stays_out_of_the_ground_while_the_same_thing_in_the_open_stays() {
        let area = Area::around(0.0, 0.0, 20.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let under_tree = x.abs() < 3.0 && y.abs() < 3.0;
                let in_the_open = (x - 10.0).abs() < 1.0 && y.abs() < 1.0;
                if under_tree {
                    points.push(LidarPoint { position: [x, y, 8.0], class: 5 });
                }
                let (z, class) = if under_tree || in_the_open { (2.5, 1) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }

        let relief = Relief::measure(&points, &photo, &[], &area);

        assert!(relief.surface.at(0.25, 0.25).abs() < 0.1);
        assert!((relief.surface.at(10.25, 0.25) - 2.5).abs() < 0.01);
    }

    #[test]
    fn a_tall_lighting_mast_on_a_square_is_flattened_while_a_pavilion_stays() {
        let area = Area::around(0.0, 0.0, 20.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if (x + 8.0).abs() < 1.25 && y.abs() < 1.25 {
                    (15.0, 1)
                } else if (x - 8.0).abs() < 3.0 && y.abs() < 3.0 {
                    (7.0, 1)
                } else {
                    (0.0, 2)
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }

        let relief = Relief::measure(&points, &photo, &[], &area);

        assert!(relief.surface.at(-8.0, 0.25).abs() < 0.1);
        assert!((relief.surface.at(8.0, 0.25) - 7.0).abs() < 0.01);
    }

    #[test]
    fn bushes_and_hedges_leave_the_ground_flat_under_the_photo() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                points.push(LidarPoint {
                    position: [x, y, 0.0],
                    class: 2,
                });
                if (x - 3.0).abs() < 1.0 && (y - 3.0).abs() < 1.0 {
                    points.push(LidarPoint {
                        position: [x, y, 1.2],
                        class: 3,
                    });
                }
                if (y + 4.0).abs() < 0.4 && x.abs() < 6.0 {
                    points.push(LidarPoint {
                        position: [x, y, 1.8],
                        class: 4,
                    });
                }
            }
        }

        let relief = Relief::measure(&points, &photo, &[], &area);

        assert!(relief.surface.at(3.0, 3.0).abs() < 0.01);
        assert!(relief.surface.at(0.0, -4.0).abs() < 0.01);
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

    #[test]
    fn a_car_parked_in_the_street_is_flattened_while_a_wall_and_a_car_in_a_courtyard_stay() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                let car = ((x + 4.0).abs() < 1.0 || (x - 6.0).abs() < 1.0) && (y + 3.0).abs() < 2.25;
                let garden_wall = (y - 3.125).abs() < 0.01 && x > -8.0 && x < 2.0;
                let (z, class) = if car {
                    (1.5, 1)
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

        let mut relief = Relief::measure(&points, &photo, &[], &area);
        relief.flatten_vehicles(&[Street {
            name: "Rue du Test".to_string(),
            line: vec![[-4.0, -10.0], [-4.0, 10.0]],
            width: Some(6.0),
        }]);

        assert!(relief.surface.at(-4.0, -3.0).abs() < 0.1);
        assert!((relief.surface.at(6.0, -3.0) - 1.5).abs() < 0.01);
        assert!((relief.surface.at(-3.0, 3.1) - 0.8).abs() < 0.01);
    }

    #[test]
    fn a_row_of_parked_cars_is_flattened_whole_even_where_its_edge_is_not_classed_unclassified() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                let parked = (3.0..5.0).contains(&x) && y.abs() < 8.0;
                let (z, class) = match (parked, x >= 4.5) {
                    (true, false) => (1.5, 1),
                    (true, true) => (1.5, 64),
                    _ => (0.0, 2),
                };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
            }
        }

        let mut relief = Relief::measure(&points, &photo, &[], &area);
        relief.flatten_vehicles(&[Street {
            name: "Rue du Test".to_string(),
            line: vec![[0.0, -10.0], [0.0, 10.0]],
            width: Some(6.0),
        }]);

        assert!(relief.surface.at(3.75, 0.0).abs() < 0.1);
        assert!(relief.surface.at(4.75, 0.0).abs() < 0.1);
    }
}
