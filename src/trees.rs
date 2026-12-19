use crate::relief::Relief;

pub struct Tree {
    pub x: f64,
    pub y: f64,
    pub ground: f64,
    pub height: f64,
}

impl Tree {
    pub fn crown_radius(&self) -> f64 {
        (self.height * 0.3).clamp(1.5, 6.0)
    }
}

pub fn find(relief: &Relief) -> Vec<Tree> {
    let crowns = &relief.crowns;
    let step = crowns.cell_size();
    let mut candidates: Vec<Tree> = crowns
        .cell_centers()
        .filter_map(|(x, y)| {
            let top = crowns.at(x, y);
            let ground = relief.surface.at(x, y);
            let highest_around = (-2..=2)
                .flat_map(|i| (-2..=2).map(move |j| (i as f64 * step, j as f64 * step)))
                .all(|(dx, dy)| {
                    let neighbor = crowns.at(x + dx, y + dy);
                    neighbor.is_nan() || neighbor <= top
                });
            (top - ground > 3.0 && highest_around).then_some(Tree { x, y, ground, height: top - ground })
        })
        .collect();
    candidates.sort_by(|a, b| b.height.total_cmp(&a.height));

    let mut trees: Vec<Tree> = Vec::new();
    for candidate in candidates {
        let apart = trees.iter().all(|tree| {
            (tree.x - candidate.x).hypot(tree.y - candidate.y) > 0.8 * (tree.crown_radius() + candidate.crown_radius())
        });
        if apart {
            trees.push(candidate);
        }
    }
    trees
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::{Area, LidarPoint};
    use image::{Rgb, RgbImage};

    #[test]
    fn two_separate_crowns_make_two_trees_and_a_crown_makes_only_one() {
        let area = Area::around(0.0, 0.0, 20.0);
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                points.push(LidarPoint { position: [x, y, 0.0], class: 2 });
                for center in [-8.0, 8.0] {
                    let distance = (x - center).hypot(y);
                    if distance < 3.0 {
                        points.push(LidarPoint { position: [x, y, 12.0 - distance], class: 5 });
                    }
                }
            }
        }
        let photo = RgbImage::from_pixel(100, 100, Rgb([60, 110, 50]));

        let trees = find(&Relief::measure(&points, &photo, &[], &area));

        assert_eq!(trees.len(), 2);
        assert!(trees.iter().all(|tree| (tree.height - 12.0).abs() < 0.5 && tree.y.abs() < 0.5));
    }
}
