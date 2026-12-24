use crate::buildings::Building;
use std::collections::HashMap;

pub struct Outlines {
    edges: Vec<[[f64; 2]; 2]>,
    buckets: HashMap<(i64, i64), Vec<usize>>,
    recorded: usize,
}

impl Outlines {
    pub fn new(buildings: &[Building]) -> Self {
        let mut outlines = Self {
            edges: Vec::new(),
            buckets: HashMap::new(),
            recorded: 0,
        };
        outlines.add(
            buildings
                .iter()
                .flat_map(|building| &building.rings)
                .flat_map(|ring| ring.windows(2).map(|pair| [pair[0], pair[1]]))
                .collect(),
        );
        outlines.recorded = outlines.edges.len();
        outlines
    }

    pub fn add_roof_edges(&mut self, edges: Vec<[[f64; 2]; 2]>) {
        self.add(edges);
    }

    fn add(&mut self, edges: Vec<[[f64; 2]; 2]>) {
        for [a, b] in edges {
            let index = self.edges.len();
            self.edges.push([a, b]);
            let low = bucket([a[0].min(b[0]) - 1.1, a[1].min(b[1]) - 1.1]);
            let high = bucket([a[0].max(b[0]) + 1.1, a[1].max(b[1]) + 1.1]);
            for column in low.0..=high.0 {
                for row in low.1..=high.1 {
                    self.buckets.entry((column, row)).or_default().push(index);
                }
            }
        }
    }

    pub fn snap(&self, point: [f64; 2]) -> [f64; 2] {
        [true, false]
            .into_iter()
            .find_map(|recorded| self.snap_among(point, recorded))
            .unwrap_or(point)
    }

    fn snap_among(&self, point: [f64; 2], recorded: bool) -> Option<[f64; 2]> {
        let corner = self
            .nearby(point, recorded)
            .flat_map(|[a, _]| Some(a).filter(|&a| distance(a, point) < 0.35))
            .min_by(|&a, &b| distance(a, point).total_cmp(&distance(b, point)));
        corner.or_else(|| self.edge_near_among(point, recorded).map(|edge| project(edge, point)))
    }

    pub fn edge_near(&self, point: [f64; 2]) -> Option<[[f64; 2]; 2]> {
        self.edge_near_among(point, true)
            .or_else(|| self.edge_near_among(point, false))
    }

    fn edge_near_among(&self, point: [f64; 2], recorded: bool) -> Option<[[f64; 2]; 2]> {
        self.nearby(point, recorded)
            .map(|edge| (edge, distance(project(edge, point), point)))
            .filter(|&(_, d)| d < 1.1)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(edge, _)| edge)
    }

    pub fn distance(&self, point: [f64; 2]) -> Option<f64> {
        self.nearby(point, true)
            .map(|edge| distance(project(edge, point), point))
            .min_by(f64::total_cmp)
    }

    fn nearby(&self, point: [f64; 2], recorded: bool) -> impl Iterator<Item = [[f64; 2]; 2]> + '_ {
        self.buckets
            .get(&bucket(point))
            .into_iter()
            .flatten()
            .filter(move |&&index| (index < self.recorded) == recorded)
            .map(|&index| self.edges[index])
    }
}

fn project([a, b]: [[f64; 2]; 2], point: [f64; 2]) -> [f64; 2] {
    let along = [b[0] - a[0], b[1] - a[1]];
    let length = along[0] * along[0] + along[1] * along[1];
    if length == 0.0 {
        return a;
    }
    let t =
        (((point[0] - a[0]) * along[0] + (point[1] - a[1]) * along[1]) / length).clamp(0.0, 1.0);
    [a[0] + t * along[0], a[1] + t * along[1]]
}

fn distance(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn bucket([x, y]: [f64; 2]) -> (i64, i64) {
    ((x / 4.0).floor() as i64, (y / 4.0).floor() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_near_a_wall_lands_on_it_and_one_near_a_corner_lands_on_the_corner() {
        let square = Building {
            rings: vec![vec![
                [0.0, 0.0],
                [10.0, 0.0],
                [10.0, 10.0],
                [0.0, 10.0],
                [0.0, 0.0],
            ]],
            ..Building::default()
        };
        let outlines = Outlines::new(&[square]);

        assert_eq!(outlines.snap([5.0, 0.4]), [5.0, 0.0]);
        assert_eq!(outlines.snap([9.8, 9.9]), [10.0, 10.0]);
        assert_eq!(outlines.snap([5.0, 3.0]), [5.0, 3.0]);
    }

    #[test]
    fn a_recorded_outline_wins_over_a_roof_edge_traced_from_the_lidar() {
        let square = Building {
            rings: vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]],
            ..Building::default()
        };
        let mut outlines = Outlines::new(&[square]);
        outlines.add_roof_edges(vec![[[0.0, 0.3], [10.0, 0.3]], [[20.0, 0.0], [20.0, 10.0]]]);

        assert_eq!(outlines.snap([5.0, 0.4]), [5.0, 0.0]);
        assert_eq!(outlines.snap([20.6, 5.0]), [20.0, 5.0]);
    }
}
