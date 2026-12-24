use crate::buildings::Building;
use crate::country::{Cover, Vegetation};
use crate::geo::area::Area;
use crate::geo::geometry::{bounds, encloses, noise};
use crate::geo::grid::{FINE_CELL, Grid};
use crate::lidar::LidarPoint;

const STEP: f64 = FINE_CELL;
const TREE_SPACING: f64 = 7.0;
const METERS_PER_FLOOR: f64 = 3.0;
const UNKNOWN_HEIGHT: f64 = 6.0;
const LOWEST_BUILDING: f64 = 2.5;

pub fn points(
    area: &Area,
    terrain: &Grid,
    buildings: &[Building],
    vegetation: &[Vegetation],
) -> Vec<LidarPoint> {
    let mut roofs = Grid::new(area, STEP);
    for building in buildings {
        let corners = building.rings.iter().flatten();
        let Some(base) = corners
            .map(|&[x, y]| terrain.at(x, y))
            .filter(|z| !z.is_nan())
            .reduce(f64::min)
        else {
            continue;
        };
        let height = building
            .height
            .or(building.floors.map(|floors| floors * METERS_PER_FLOOR))
            .unwrap_or(UNKNOWN_HEIGHT)
            .max(LOWEST_BUILDING);
        let (low, high) = bounds(&building.rings);
        let inside: Vec<(f64, f64)> = roofs
            .cell_centers_between(low, high)
            .filter(|&(x, y)| encloses(&building.rings, x, y))
            .collect();
        for (x, y) in inside {
            roofs.raise(x, y, base + height);
        }
    }

    let mut points: Vec<LidarPoint> = roofs
        .cell_centers()
        .map(|(x, y)| match roofs.at(x, y) {
            roof if roof.is_nan() => LidarPoint {
                position: [x, y, terrain.at(x, y)],
                class: 2,
            },
            roof => LidarPoint {
                position: [x, y, roof],
                class: 6,
            },
        })
        .collect();

    for zone in vegetation.iter().filter(|zone| zone.cover != Cover::Open) {
        let conifers = zone.cover == Cover::Conifers;
        let (low, high) = bounds(&zone.rings);
        let mut x = (low[0] / TREE_SPACING).floor() * TREE_SPACING;
        while x <= high[0] {
            let mut y = (low[1] / TREE_SPACING).floor() * TREE_SPACING;
            while y <= high[1] {
                let chance = |salt: f64| noise(x, y, salt);
                let tree_x = x + (chance(1.0) - 0.5) * TREE_SPACING * 0.6;
                let tree_y = y + (chance(2.0) - 0.5) * TREE_SPACING * 0.6;
                let inside_area = tree_x > area.min_x
                    && tree_x < area.max_x
                    && tree_y > area.min_y
                    && tree_y < area.max_y;
                if inside_area
                    && encloses(&zone.rings, tree_x, tree_y)
                    && roofs.at(tree_x, tree_y).is_nan()
                {
                    let height = 8.0 + 6.0 * chance(3.0);
                    add_crown(&mut points, terrain, [tree_x, tree_y], height, conifers);
                }
                y += TREE_SPACING;
            }
            x += TREE_SPACING;
        }
    }
    points
}

fn add_crown(
    points: &mut Vec<LidarPoint>,
    terrain: &Grid,
    [x, y]: [f64; 2],
    height: f64,
    conifer: bool,
) {
    let ground = terrain.at(x, y);
    let radius = if conifer { height * 0.22 } else { height * 0.3 };
    let reach = (radius / STEP).ceil() as i32;
    for i in -reach..=reach {
        for j in -reach..=reach {
            let (dx, dy) = (i as f64 * STEP, j as f64 * STEP);
            let share = dx.hypot(dy) / radius;
            if share > 1.0 {
                continue;
            }
            let drop = if conifer {
                share * 0.7 * height
            } else {
                share * share * 0.4 * height
            };
            points.push(LidarPoint {
                position: [x + dx, y + dy, ground + height - drop],
                class: 5,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sloping_terrain(area: &Area) -> Grid {
        let mut terrain = Grid::new(area, 1.0);
        let cells: Vec<(f64, f64)> = terrain.cell_centers().collect();
        for (x, y) in cells {
            terrain.set(x, y, 100.0 + 0.1 * x);
        }
        terrain
    }

    #[test]
    fn without_lidar_the_ground_follows_the_terrain_and_a_building_rises_to_its_bd_topo_height() {
        let area = Area::around(0.0, 0.0, 20.0);
        let terrain = sloping_terrain(&area);
        let outline = vec![vec![
            [-5.0, -5.0],
            [5.0, -5.0],
            [5.0, 5.0],
            [-5.0, 5.0],
            [-5.0, -5.0],
        ]];
        let building = Building {
            rings: outline,
            height: Some(12.0),
            ..Building::default()
        };

        let points = points(&area, &terrain, &[building], &[]);

        let at = |x: f64, y: f64| {
            points
                .iter()
                .find(|point| {
                    (point.position[0] - x).abs() < 0.01 && (point.position[1] - y).abs() < 0.01
                })
                .unwrap()
        };
        assert_eq!(at(10.25, 0.25).class, 2);
        assert!((at(10.25, 0.25).position[2] - (100.0 + 0.1 * 10.5)).abs() < 0.11);
        assert_eq!(at(0.25, 0.25).class, 6);
        assert!((at(0.25, 0.25).position[2] - (99.5 + 12.0)).abs() < 0.11);
    }

    #[test]
    fn a_wood_grows_trees_but_open_ground_does_not() {
        let area = Area::around(0.0, 0.0, 30.0);
        let terrain = sloping_terrain(&area);
        let square = vec![vec![
            [-20.0, -20.0],
            [20.0, -20.0],
            [20.0, 20.0],
            [-20.0, 20.0],
            [-20.0, -20.0],
        ]];
        let wood = Vegetation {
            cover: Cover::Trees,
            rings: square.clone(),
        };
        let hedge = Vegetation {
            cover: Cover::Open,
            rings: square,
        };

        let crowns = |zone: Vegetation| {
            points(&area, &terrain, &[], &[zone])
                .iter()
                .filter(|point| point.class == 5)
                .count()
        };

        assert!(crowns(wood) > 100);
        assert_eq!(crowns(hedge), 0);
    }
}
