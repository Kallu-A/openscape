pub mod roofing;
pub mod roofs;
pub mod solar;
pub mod trees;
mod cleanup;
mod lean;

use crate::buildings::Building;
use crate::buildings::facades::Style;
use crate::country::Street;
use crate::geo::area::Area;
use crate::geo::geometry::{Ring, bounds, encloses};
use crate::geo::grid::{FINE_CELL, Grid};
use crate::lidar::LidarPoint;
use crate::photo::photo_color;
use image::RgbImage;
use rayon::prelude::*;
use roofs::{Chimney, RoofPlanes};

const USUAL_ROADWAY: f64 = 5.0;
const PARKING_LANE: f64 = 5.0;
const UNDER_CROWN: f64 = 1.0;
const FACADE_FLOOR: f64 = 120.0;

pub struct Lamp {
    pub x: f64,
    pub y: f64,
    pub ground: f64,
    pub top: f64,
}

pub struct WaterBody {
    pub rings: Vec<Ring>,
    pub level: f64,
}

pub struct Relief {
    pub ground: Grid,
    pub top: Grid,
    pub surface: Grid,
    pub crowns: Grid,
    pub photo_top: Grid,
    pub buildings: Grid,
    pub bridges: Grid,
    pub loose: Grid,
    pub water: Grid,
    pub waters: Vec<WaterBody>,
    pub chimneys: Vec<Chimney>,
    pub roof_planes: Vec<RoofPlanes>,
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
        let lowest = points
            .iter()
            .map(|point| point.position[2])
            .fold(f64::INFINITY, f64::min);
        let mut ground = Grid::new(area, 4.0);
        let mut top = Grid::new(area, FINE_CELL);
        let mut surface = Grid::new(area, FINE_CELL);
        let mut crowns = Grid::new(area, FINE_CELL);
        let mut bridges = Grid::new(area, FINE_CELL);
        let mut loose = Grid::new(area, FINE_CELL);
        for point in points {
            let [x, y, z] = point.position;
            if point.class == 2 {
                ground.lower(x, y, z);
            }
            if point.class == 17 {
                bridges.raise(x, y, z);
            }
            if point.class == 1 {
                loose.raise(x, y, z);
            }
            top.raise(x, y, z);
            match point.class {
                5 => crowns.raise(x, y, z),
                1 | 3 | 4 => {}
                _ => surface.raise(x, y, z),
            }
        }
        let mut with_objects = surface.clone();
        for (x, y) in loose.cell_centers().collect::<Vec<_>>() {
            let (object, crown) = (loose.at(x, y), crowns.at(x, y));
            if object.is_nan() {
                continue;
            }
            with_objects.raise(x, y, object);
            if crown.is_nan() || crown < object + UNDER_CROWN {
                surface.raise(x, y, object);
            }
        }
        ground.fill_holes(lowest);
        top.fill_holes(lowest);
        surface.fill_holes(lowest);
        with_objects.fill_holes(lowest);
        let building_cells = building_grid(buildings, area);
        let lamps = cleanup::clear_poles(&mut with_objects, &building_cells, area);
        cleanup::clear_poles(&mut surface, &building_cells, area);
        cleanup::clear_masts(&mut surface, &ground, &building_cells);
        cleanup::cut_to_outlines(&mut surface, &ground, &building_cells);
        let (chimneys, roof_planes) = roofs::flatten(&mut surface, &building_cells, buildings.len());
        let lean = lean::estimate_lean(&top, &ground, photo, area);
        let mut relief = Self {
            ground,
            top,
            surface,
            crowns,
            photo_top: Grid::new(area, FINE_CELL),
            buildings: building_cells,
            bridges,
            loose,
            water: Grid::new(area, FINE_CELL),
            waters: Vec::new(),
            chimneys,
            roof_planes,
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
                point.class == 6
                    && z < relief.top.at(x, y) - 1.5
                    && relief.seen_on_photo(point.position, 0.5)
            })
            .map(|point| {
                let [x, y, _] = point.position;
                let [photo_x, photo_y] = relief.on_photo(point.position);
                (
                    relief.building_at(x, y),
                    photo_color(photo, area, photo_x, photo_y),
                )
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
            .filter(|point| {
                matches!(point.class, 3..=5) && relief.seen_on_photo(point.position, 0.5)
            })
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

    pub fn flatten_vehicles(&mut self, streets: &[Street]) {
        if streets.is_empty() {
            return;
        }
        let on_road = |x: f64, y: f64| {
            streets.iter().any(|street| {
                let reach = street.width.unwrap_or(USUAL_ROADWAY) / 2.0 + PARKING_LANE;
                street
                    .line
                    .windows(2)
                    .any(|pair| cleanup::distance_to_segment([x, y], pair[0], pair[1]) <= reach)
            })
        };
        cleanup::clear_vehicles(&mut self.surface, &self.loose, &self.buildings, on_road);
        self.surface.fill_holes(self.lowest);
    }

    pub fn lay_water(&mut self, water: &[Vec<Ring>]) {
        for rings in water {
            let (low, high) = bounds(rings);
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
            self.waters.push(WaterBody {
                rings: rings.clone(),
                level,
            });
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
        [
            (0.0, 0.0),
            (step, 0.0),
            (-step, 0.0),
            (0.0, step),
            (0.0, -step),
        ]
        .iter()
        .map(|(dx, dy)| self.buildings.at(x + dx, y + dy))
        .find(|building| !building.is_nan())
        .map(|building| building as usize)
    }

    pub fn facade_at(&self, x: f64, y: f64) -> [f64; 3] {
        out_of_shadow(
            self.building_at(x, y)
                .and_then(|building| self.building_facades[building])
                .unwrap_or(self.facade),
        )
    }

    pub fn hidden_color(&self, class: u8, x: f64, y: f64) -> [f64; 3] {
        match class {
            3..=5 => self.canopy.map(|channel| channel * 0.75),
            2 | 9 | 17 => [125.0, 122.0, 115.0],
            _ => self.facade_at(x, y),
        }
    }
}

fn out_of_shadow(color: [f64; 3]) -> [f64; 3] {
    let luminance = 0.299 * color[0] + 0.587 * color[1] + 0.114 * color[2];
    if luminance <= 0.0 || luminance >= FACADE_FLOOR {
        return color;
    }
    color.map(|channel| (channel * FACADE_FLOOR / luminance).min(255.0))
}

pub fn median(colors: &[[u8; 3]]) -> [f64; 3] {
    [0, 1, 2].map(|channel| {
        let mut values: Vec<u8> = colors.iter().map(|color| color[channel]).collect();
        values.sort_unstable();
        values[values.len() / 2] as f64
    })
}

fn building_grid(buildings: &[Building], area: &Area) -> Grid {
    let mut grid = Grid::new(area, FINE_CELL);
    for (index, building) in buildings.iter().enumerate() {
        let rings = &building.rings;
        let (low, high) = bounds(rings);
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

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn a_facade_color_taken_in_the_shade_is_lifted_out_of_it_while_a_sunny_one_stays() {
        let shaded = out_of_shadow([60.0, 50.0, 30.0]);
        let luminance = 0.299 * shaded[0] + 0.587 * shaded[1] + 0.114 * shaded[2];

        assert!((luminance - FACADE_FLOOR).abs() < 0.01);
        assert!((shaded[0] / shaded[2] - 2.0).abs() < 0.01);
        assert_eq!(out_of_shadow([200.0, 188.0, 168.0]), [200.0, 188.0, 168.0]);
    }

    #[test]
    fn the_cells_of_a_building_belong_to_it_but_not_its_courtyard() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outer = vec![
            [-10.0, -10.0],
            [10.0, -10.0],
            [10.0, 10.0],
            [-10.0, 10.0],
            [-10.0, -10.0],
        ];
        let courtyard = vec![
            [-3.0, -3.0],
            [3.0, -3.0],
            [3.0, 3.0],
            [-3.0, 3.0],
            [-3.0, -3.0],
        ];

        let grid = building_grid(
            &[Building {
                rings: vec![outer, courtyard],
                ..Building::default()
            }],
            &area,
        );

        assert_eq!(grid.at(7.0, 7.0), 0.0);
        assert!(grid.at(0.0, 0.0).is_nan());
        assert!(grid.at(15.0, 0.0).is_nan());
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
                    points.push(LidarPoint {
                        position: [x, y, 0.3 + ripple],
                        class: 9,
                    });
                } else {
                    points.push(LidarPoint {
                        position: [x, y, 5.0],
                        class: 2,
                    });
                }
                if x.abs() < 6.0 && y.abs() < 1.0 {
                    points.push(LidarPoint {
                        position: [x, y, 6.0],
                        class: 17,
                    });
                }
            }
        }
        let river = vec![vec![vec![
            [-5.0, -10.0],
            [5.0, -10.0],
            [5.0, 10.0],
            [-5.0, 10.0],
            [-5.0, -10.0],
        ]]];

        let mut relief = Relief::measure(&points, &photo, &[], &area);
        relief.lay_water(&river);

        let level = relief.surface.at(3.25, 4.25);
        assert!(level < 0.5);
        assert_eq!(relief.surface.at(-2.75, -6.25), level);
        assert_eq!(relief.water.at(-2.75, -6.25), level);
        assert!((relief.surface.at(0.25, 0.25) - 6.0).abs() < 0.01);
    }
}
