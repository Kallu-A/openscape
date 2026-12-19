use crate::facades::Style;
use crate::geoplateforme::Building;
use crate::grid::Grid;
use crate::roofs::{self, Chimney};
use crate::scene::{Area, LidarPoint, photo_color};
use image::{RgbImage, imageops};
use rayon::prelude::*;

pub struct Lamp {
    pub x: f64,
    pub y: f64,
    pub ground: f64,
    pub top: f64,
}

pub struct Relief {
    pub ground: Grid,
    pub top: Grid,
    pub surface: Grid,
    pub crowns: Grid,
    pub photo_top: Grid,
    pub buildings: Grid,
    pub bridges: Grid,
    pub water: Grid,
    pub chimneys: Vec<Chimney>,
    pub lamps: Vec<Lamp>,
    pub facade: [f64; 3],
    pub canopy: [f64; 3],
    pub building_facades: Vec<Option<[f64; 3]>>,
    pub lean: [f64; 2],
    pub lowest: f64,
}

impl Relief {
    pub fn measure(
        points: &[LidarPoint],
        photo: &RgbImage,
        buildings: &[Building],
        area: &Area,
    ) -> Self {
        let lowest = points.iter().map(|point| point.position[2]).fold(f64::INFINITY, f64::min);
        let mut ground = Grid::new(area, 10.0);
        let mut top = Grid::new(area, 0.5);
        let mut surface = Grid::new(area, 0.5);
        let mut crowns = Grid::new(area, 0.5);
        let mut bridges = Grid::new(area, 0.5);
        for point in points {
            let [x, y, z] = point.position;
            if point.class == 2 {
                ground.lower(x, y, z);
            }
            if point.class == 17 {
                bridges.raise(x, y, z);
            }
            top.raise(x, y, z);
            if point.class == 5 {
                crowns.raise(x, y, z);
            } else {
                surface.raise(x, y, z);
            }
        }
        ground.fill_holes(lowest);
        top.fill_holes(lowest);
        surface.fill_holes(lowest);
        let building_cells = building_grid(buildings, area);
        let lamps = clear_poles(&mut surface, &building_cells, area);
        cut_to_outlines(&mut surface, &building_cells);
        let chimneys = roofs::flatten(&mut surface, &building_cells, buildings.len());
        let lean = estimate_lean(&top, &ground, photo, area);
        let mut relief = Self {
            ground,
            top,
            surface,
            crowns,
            photo_top: Grid::new(area, 0.5),
            buildings: building_cells,
            bridges,
            water: Grid::new(area, 0.5),
            chimneys,
            lamps,
            facade: [200.0, 188.0, 168.0],
            canopy: [80.0, 105.0, 65.0],
            building_facades: vec![None; buildings.len()],
            lean,
            lowest,
        };
        for point in points {
            let [x, y] = relief.on_photo(point.position);
            relief.photo_top.raise(x, y, point.position[2]);
        }

        let facade_samples: Vec<(Option<usize>, [u8; 3])> = points
            .par_iter()
            .filter(|point| {
                let [x, y, z] = point.position;
                point.class == 6 && z < relief.top.at(x, y) - 1.5 && relief.seen_on_photo(point.position, 0.5)
            })
            .map(|point| {
                let [x, y, _] = point.position;
                let [photo_x, photo_y] = relief.on_photo(point.position);
                (relief.building_at(x, y), photo_color(photo, area, photo_x, photo_y))
            })
            .collect();
        let colors: Vec<[u8; 3]> = facade_samples.iter().map(|&(_, color)| color).collect();
        if colors.len() >= 100 {
            relief.facade = median(&colors);
        }
        let mut per_building = vec![Vec::new(); buildings.len()];
        for (building, color) in facade_samples {
            if let Some(building) = building {
                per_building[building].push(color);
            }
        }
        let canopy: Vec<[u8; 3]> = points
            .par_iter()
            .filter(|point| matches!(point.class, 3..=5) && relief.seen_on_photo(point.position, 0.5))
            .map(|point| {
                let [photo_x, photo_y] = relief.on_photo(point.position);
                photo_color(photo, area, photo_x, photo_y)
            })
            .collect();
        if canopy.len() >= 100 {
            relief.canopy = median(&canopy);
        }
        relief.building_facades = per_building
            .iter()
            .zip(buildings)
            .map(|(colors, building)| {
                if colors.len() >= 30 {
                    Some(median(colors))
                } else {
                    Style::of(Some(building)).look.material.color()
                }
            })
            .collect();
        relief
    }

    pub fn lay_water(&mut self, water: &[Vec<Vec<[f64; 2]>>]) {
        for rings in water {
            let corners = rings.iter().flatten();
            let low = corners.clone().fold([f64::INFINITY; 2], |low, p| [low[0].min(p[0]), low[1].min(p[1])]);
            let high = corners.fold([f64::NEG_INFINITY; 2], |high, p| [high[0].max(p[0]), high[1].max(p[1])]);
            let open: Vec<(f64, f64)> = self
                .surface
                .cell_centers_between(low, high)
                .filter(|&(x, y)| encloses(rings, x, y) && self.bridges.at(x, y).is_nan())
                .collect();
            if open.is_empty() {
                continue;
            }
            let mut heights: Vec<f64> = open.iter().map(|&(x, y)| self.surface.at(x, y)).collect();
            heights.sort_by(f64::total_cmp);
            let level = heights[heights.len() / 20];
            for (x, y) in open {
                self.surface.set(x, y, level);
                self.water.set(x, y, level);
            }
        }
    }

    pub fn on_photo(&self, [x, y, z]: [f64; 3]) -> [f64; 2] {
        let height = z - self.ground.at(x, y);
        [x + self.lean[0] * height, y + self.lean[1] * height]
    }

    pub fn seen_on_photo(&self, position: [f64; 3], tolerance: f64) -> bool {
        let [x, y] = self.on_photo(position);
        let highest = self.photo_top.at(x, y);
        highest.is_nan() || position[2] >= highest - tolerance
    }

    pub fn building_at(&self, x: f64, y: f64) -> Option<usize> {
        let step = self.buildings.cell_size();
        [(0.0, 0.0), (step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)]
            .iter()
            .map(|(dx, dy)| self.buildings.at(x + dx, y + dy))
            .find(|building| !building.is_nan())
            .map(|building| building as usize)
    }

    pub fn facade_at(&self, x: f64, y: f64) -> [f64; 3] {
        self.building_at(x, y)
            .and_then(|building| self.building_facades[building])
            .unwrap_or(self.facade)
    }

    pub fn hidden_color(&self, class: u8, x: f64, y: f64) -> [f64; 3] {
        match class {
            3..=5 => self.canopy.map(|channel| channel * 0.75),
            2 | 9 | 17 => [125.0, 122.0, 115.0],
            _ => self.facade_at(x, y),
        }
    }
}

pub fn median(colors: &[[u8; 3]]) -> [f64; 3] {
    [0, 1, 2].map(|channel| {
        let mut values: Vec<u8> = colors.iter().map(|color| color[channel]).collect();
        values.sort_unstable();
        values[values.len() / 2] as f64
    })
}

fn building_grid(buildings: &[Building], area: &Area) -> Grid {
    let mut grid = Grid::new(area, 0.5);
    for (index, building) in buildings.iter().enumerate() {
        let rings = &building.rings;
        let corners = rings.iter().flatten();
        let low = corners.clone().fold([f64::INFINITY; 2], |low, p| [low[0].min(p[0]), low[1].min(p[1])]);
        let high = corners.fold([f64::NEG_INFINITY; 2], |high, p| [high[0].max(p[0]), high[1].max(p[1])]);
        let inside: Vec<(f64, f64)> = grid
            .cell_centers_between(low, high)
            .filter(|&(x, y)| encloses(rings, x, y))
            .collect();
        for (x, y) in inside {
            grid.set(x, y, index as f64);
        }
    }
    grid
}

fn clear_poles(surface: &mut Grid, buildings: &Grid, area: &Area) -> Vec<Lamp> {
    let step = surface.cell_size();
    let lines = [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, -1.0), (2.0, 1.0), (1.0, 2.0), (2.0, -1.0), (1.0, -2.0)];
    let along = |grid: &Grid, x: f64, y: f64, (dx, dy): (f64, f64), pick: fn(f64, f64) -> f64| {
        [-1.0, 0.0, 1.0]
            .iter()
            .map(|reach| grid.at(x + reach * dx * step, y + reach * dy * step))
            .fold(f64::NAN, pick)
    };
    let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
    let mut kept = vec![f64::NEG_INFINITY; cells.len()];
    for line in lines {
        let lows: Vec<f64> = cells.par_iter().map(|&(x, y)| along(surface, x, y, line, f64::min)).collect();
        let mut eroded = Grid::new(area, step);
        for (&(x, y), low) in cells.iter().zip(lows) {
            eroded.set(x, y, low);
        }
        let opened: Vec<f64> = cells.par_iter().map(|&(x, y)| along(&eroded, x, y, line, f64::max)).collect();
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
                poles.push(Lamp { x, y, ground: opened, top: z });
            }
        }
    }
    poles.sort_by(|a, b| (b.top - b.ground).total_cmp(&(a.top - a.ground)));
    let mut lamps: Vec<Lamp> = Vec::new();
    for pole in poles {
        if lamps.iter().all(|lamp| (lamp.x - pole.x).hypot(lamp.y - pole.y) > 3.0) {
            lamps.push(pole);
        }
    }
    lamps
}

fn cut_to_outlines(surface: &mut Grid, buildings: &Grid) {
    let step = surface.cell_size();
    let around = |x: f64, y: f64, reach: i32| {
        (-reach..=reach).flat_map(move |i| (-reach..=reach).map(move |j| (x + i as f64 * step, y + j as f64 * step)))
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

pub fn encloses(rings: &[Vec<[f64; 2]>], x: f64, y: f64) -> bool {
    let mut inside = false;
    for ring in rings {
        for (a, b) in ring.iter().zip(ring.iter().skip(1)) {
            if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                inside = !inside;
            }
        }
    }
    inside
}

fn estimate_lean(top: &Grid, ground: &Grid, photo: &RgbImage, area: &Area) -> [f64; 2] {
    let step = top.cell_size();
    let roof_edges: Vec<(f64, f64, f64)> = top
        .cell_centers()
        .filter_map(|(x, y)| {
            let z = top.at(x, y);
            let height = z - ground.at(x, y);
            let drops = [(step, 0.0), (-step, 0.0), (0.0, step), (0.0, -step)]
                .iter()
                .any(|(dx, dy)| z - top.at(x + dx, y + dy) > 2.5);
            (height > 3.0 && drops).then_some((x, y, height))
        })
        .collect();
    if roof_edges.is_empty() {
        return [0.0, 0.0];
    }
    let samples: Vec<_> = roof_edges.iter().step_by(roof_edges.len() / 20_000 + 1).collect();

    let edges = edge_strength(photo);
    let (width, height) = (photo.width() as usize, photo.height() as usize);
    let pixels_per_meter = width as f64 / (area.max_x - area.min_x);
    let score = |lean: [f64; 2]| -> f64 {
        samples
            .iter()
            .map(|&&(x, y, above_ground)| {
                let column = (x + lean[0] * above_ground - area.min_x) * pixels_per_meter;
                let row = (area.max_y - y - lean[1] * above_ground) * pixels_per_meter;
                if column < 0.0 || row < 0.0 || column >= width as f64 || row >= height as f64 {
                    0.0
                } else {
                    edges[row as usize * width + column as usize]
                }
            })
            .sum()
    };

    let leans: Vec<[f64; 2]> = (-40..=40)
        .flat_map(|east| (-40..=40).map(move |north| [east as f64 * 0.01, north as f64 * 0.01]))
        .collect();
    let scores: Vec<f64> = leans.par_iter().map(|&lean| score(lean)).collect();
    let mut best = [0.0, 0.0];
    let mut best_score = score(best);
    for (lean, lean_score) in leans.into_iter().zip(scores) {
        if lean_score > best_score {
            best = lean;
            best_score = lean_score;
        }
    }
    best
}

fn edge_strength(photo: &RgbImage) -> Vec<f64> {
    let gray = imageops::fast_blur(&imageops::grayscale(photo), 1.0);
    let (width, height) = gray.dimensions();
    let value = |column: u32, row: u32| gray.get_pixel(column, row).0[0] as f64;
    let mut strength = vec![0.0; (width * height) as usize];
    for row in 1..height.saturating_sub(1) {
        for column in 1..width.saturating_sub(1) {
            let east = value(column + 1, row) - value(column - 1, row);
            let south = value(column, row + 1) - value(column, row - 1);
            strength[(row * width + column) as usize] = east.hypot(south);
        }
    }
    strength
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn the_cells_of_a_building_belong_to_it_but_not_its_courtyard() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outer = vec![[-10.0, -10.0], [10.0, -10.0], [10.0, 10.0], [-10.0, 10.0], [-10.0, -10.0]];
        let courtyard = vec![[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0], [-3.0, -3.0]];

        let grid = building_grid(&[Building { rings: vec![outer, courtyard], ..Building::default() }], &area);

        assert_eq!(grid.at(7.0, 7.0), 0.0);
        assert!(grid.at(0.0, 0.0).is_nan());
        assert!(grid.at(15.0, 0.0).is_nan());
    }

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
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let outline = vec![vec![[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0], [-5.0, -5.0]]];
        let buildings = [Building { rings: outline, ..Building::default() }];

        let relief = Relief::measure(&points, &photo, &buildings, &area);

        assert!(relief.surface.at(5.75, 0.25) < 0.1);
        assert!((relief.surface.at(-4.75, 0.25) - 10.0).abs() < 0.01);
    }

    #[test]
    fn a_river_lies_flat_at_its_level_but_the_bridge_over_it_stays() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                let ripple = 0.2 * (x * 3.1 + y * 1.7).sin();
                if x.abs() < 5.0 {
                    points.push(LidarPoint { position: [x, y, 0.3 + ripple], class: 9 });
                } else {
                    points.push(LidarPoint { position: [x, y, 5.0], class: 2 });
                }
                if x.abs() < 6.0 && y.abs() < 1.0 {
                    points.push(LidarPoint { position: [x, y, 6.0], class: 17 });
                }
            }
        }
        let river = vec![vec![vec![[-5.0, -10.0], [5.0, -10.0], [5.0, 10.0], [-5.0, 10.0], [-5.0, -10.0]]]];

        let mut relief = Relief::measure(&points, &photo, &[], &area);
        relief.lay_water(&river);

        let level = relief.surface.at(3.25, 4.25);
        assert!(level < 0.5);
        assert_eq!(relief.surface.at(-2.75, -6.25), level);
        assert_eq!(relief.water.at(-2.75, -6.25), level);
        assert!((relief.surface.at(0.25, 0.25) - 6.0).abs() < 0.01);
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
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        points.push(LidarPoint { position: [-4.1, -4.1, 8.0], class: 1 });

        let relief = Relief::measure(&points, &photo, &[], &area);

        assert!(relief.surface.at(-4.1, -4.1) < 0.1);
        assert!((relief.surface.at(4.0, 4.0) - 3.0).abs() < 0.01);
        assert!((relief.surface.at(-3.0, 3.1) - 0.8).abs() < 0.01);
        assert_eq!(relief.lamps.len(), 1);
        assert!((relief.lamps[0].top - 8.0).abs() < 0.01 && relief.lamps[0].x < -3.5);
    }

    #[test]
    fn a_roof_leaning_on_the_photo_is_measured_from_its_edges() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut top = Grid::new(&area, 0.5);
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let z = if x.abs() < 5.0 && y.abs() < 5.0 { 10.0 } else { 0.0 };
                top.raise(x, y, z);
            }
        }
        let mut ground = Grid::new(&area, 10.0);
        ground.fill_holes(0.0);
        let photo = RgbImage::from_fn(200, 200, |column, row| {
            let x = -20.0 + (column as f64 + 0.5) * 0.2;
            let y = 20.0 - (row as f64 + 0.5) * 0.2;
            if (x - 2.0).abs() < 5.0 && y.abs() < 5.0 { Rgb([255, 255, 255]) } else { Rgb([0, 0, 0]) }
        });

        let lean = estimate_lean(&top, &ground, &photo, &area);

        assert!((lean[0] - 0.2).abs() < 0.05, "east lean {}", lean[0]);
        assert!(lean[1].abs() < 0.05, "north lean {}", lean[1]);
    }
}
