use crate::geo::grid::Grid;
use crate::relief::Relief;
use rayon::prelude::*;

pub struct Tree {
    pub x: f64,
    pub y: f64,
    pub ground: f64,
    pub height: f64,
    pub crown_radius: f64,
    pub conifer: bool,
}

pub fn find(relief: &Relief) -> Vec<Tree> {
    let crowns = &relief.crowns;
    let step = crowns.cell_size();
    let cells: Vec<(f64, f64)> = crowns.cell_centers().collect();
    let mut candidates: Vec<Tree> = cells
        .par_iter()
        .filter_map(|&(x, y)| {
            let top = crowns.at(x, y);
            let ground = relief.surface.at(x, y);
            let highest_around = (-2..=2)
                .flat_map(|i| (-2..=2).map(move |j| (i as f64 * step, j as f64 * step)))
                .all(|(dx, dy)| {
                    let neighbor = crowns.at(x + dx, y + dy);
                    neighbor.is_nan() || neighbor <= top
                });
            let height = top - ground;
            let crown_radius = (height * 0.3).clamp(1.5, 6.0);
            (height > 3.0 && highest_around).then(|| Tree {
                x,
                y,
                ground,
                height,
                crown_radius,
                conifer: pointed(crowns, x, y, top, crown_radius),
            })
        })
        .collect();
    candidates.sort_by(|a, b| b.height.total_cmp(&a.height));

    let mut trees: Vec<Tree> = Vec::new();
    for candidate in candidates {
        let apart = trees.iter().all(|tree| {
            (tree.x - candidate.x).hypot(tree.y - candidate.y)
                > 0.8 * (tree.crown_radius + candidate.crown_radius)
        });
        if apart {
            trees.push(candidate);
        }
    }
    for tree in &mut trees {
        tree.crown_radius = tree.crown_radius.min(clearance(relief, tree));
    }
    trees.retain(|tree| tree.crown_radius >= 1.0);
    trees
}

fn pointed(crowns: &Grid, x: f64, y: f64, top: f64, radius: f64) -> bool {
    let step = crowns.cell_size();
    let reach = (radius / step).ceil() as i32;
    let heights: Vec<f64> = (-reach..=reach)
        .flat_map(|i| (-reach..=reach).map(move |j| (i as f64 * step, j as f64 * step)))
        .filter(|(dx, dy)| dx.hypot(*dy) <= radius)
        .map(|(dx, dy)| crowns.at(x + dx, y + dy))
        .filter(|z| !z.is_nan())
        .collect();
    let near_top = heights.iter().filter(|&&z| z > top - 1.5).count();
    heights.len() >= 10 && (near_top as f64) < 0.15 * heights.len() as f64
}

fn clearance(relief: &Relief, tree: &Tree) -> f64 {
    let surface = &relief.surface;
    let step = surface.cell_size();
    let reach = (tree.crown_radius / step).ceil() as i32;
    let mut nearest = tree.crown_radius;
    for i in -reach..=reach {
        for j in -reach..=reach {
            let (dx, dy) = (i as f64 * step, j as f64 * step);
            let distance = dx.hypot(dy);
            if distance < nearest && surface.at(tree.x + dx, tree.y + dy) > tree.ground + 2.5 {
                nearest = distance;
            }
        }
    }
    nearest
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::area::Area;
    use crate::lidar::LidarPoint;
    use image::{Rgb, RgbImage};

    #[test]
    fn two_separate_crowns_make_two_trees_and_a_crown_makes_only_one() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                points.push(LidarPoint {
                    position: [x, y, 0.0],
                    class: 2,
                });
                for center in [-8.0, 8.0] {
                    let distance = (x - center).hypot(y);
                    if distance < 3.0 {
                        points.push(LidarPoint {
                            position: [x, y, 12.0 - distance],
                            class: 5,
                        });
                    }
                }
            }
        }
        let photo = RgbImage::from_pixel(100, 100, Rgb([60, 110, 50]));

        let trees = find(&Relief::measure(&points, &photo, &[], &area));

        assert_eq!(trees.len(), 2);
        assert!(
            trees
                .iter()
                .all(|tree| (tree.height - 12.0).abs() < 0.5 && tree.y.abs() < 0.5)
        );
    }

    #[test]
    fn a_pointed_crown_is_a_conifer_and_a_rounded_one_is_not() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                points.push(LidarPoint {
                    position: [x, y, 0.0],
                    class: 2,
                });
                let fir = (x + 8.0).hypot(y);
                if fir < 4.0 {
                    points.push(LidarPoint {
                        position: [x, y, 15.0 - 2.5 * fir],
                        class: 5,
                    });
                }
                let oak = (x - 8.0).hypot(y);
                if oak < 4.0 {
                    points.push(LidarPoint {
                        position: [x, y, 12.0 - oak * oak / 8.0],
                        class: 5,
                    });
                }
            }
        }
        let photo = RgbImage::from_pixel(100, 100, Rgb([60, 110, 50]));

        let mut trees = find(&Relief::measure(&points, &photo, &[], &area));
        trees.sort_by(|a, b| a.x.total_cmp(&b.x));

        assert_eq!(trees.len(), 2);
        assert!(trees[0].conifer);
        assert!(!trees[1].conifer);
    }

    #[test]
    fn a_crown_stops_at_the_building_next_to_the_tree() {
        let area = Area::around(0.0, 0.0, 10.0);
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x >= 2.0 { (15.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint {
                    position: [x, y, z],
                    class,
                });
                if x.hypot(y) < 3.0 && x < 2.0 {
                    points.push(LidarPoint {
                        position: [x, y, 12.0 - x.hypot(y)],
                        class: 5,
                    });
                }
            }
        }
        let photo = RgbImage::from_pixel(80, 80, Rgb([60, 110, 50]));

        let trees = find(&Relief::measure(&points, &photo, &[], &area));

        assert_eq!(trees.len(), 1);
        assert!(trees[0].crown_radius <= 2.5);
    }
}
