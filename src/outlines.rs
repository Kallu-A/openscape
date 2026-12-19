use std::collections::HashMap;

pub struct Outlines {
    edges: Vec<[[f64; 2]; 2]>,
    buckets: HashMap<(i64, i64), Vec<usize>>,
}

impl Outlines {
    pub fn new(building_outlines: &[Vec<Vec<[f64; 2]>>]) -> Self {
        let edges: Vec<[[f64; 2]; 2]> = building_outlines
            .iter()
            .flatten()
            .flat_map(|ring| ring.windows(2).map(|pair| [pair[0], pair[1]]))
            .collect();
        let mut buckets: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        for (index, [a, b]) in edges.iter().enumerate() {
            let low = bucket([a[0].min(b[0]) - 1.1, a[1].min(b[1]) - 1.1]);
            let high = bucket([a[0].max(b[0]) + 1.1, a[1].max(b[1]) + 1.1]);
            for column in low.0..=high.0 {
                for row in low.1..=high.1 {
                    buckets.entry((column, row)).or_default().push(index);
                }
            }
        }
        Self { edges, buckets }
    }

    pub fn snap(&self, point: [f64; 2]) -> [f64; 2] {
        let Some(nearby) = self.buckets.get(&bucket(point)) else {
            return point;
        };
        let distance = |other: [f64; 2]| (other[0] - point[0]).hypot(other[1] - point[1]);
        let mut corner: Option<([f64; 2], f64)> = None;
        let mut edge: Option<([f64; 2], f64)> = None;
        for &index in nearby {
            let [a, b] = self.edges[index];
            let d = distance(a);
            if d < 0.35 && corner.is_none_or(|(_, best)| d < best) {
                corner = Some((a, d));
            }
            let along = [b[0] - a[0], b[1] - a[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            if length == 0.0 {
                continue;
            }
            let t = (((point[0] - a[0]) * along[0] + (point[1] - a[1]) * along[1]) / length).clamp(0.0, 1.0);
            let projected = [a[0] + t * along[0], a[1] + t * along[1]];
            let d = distance(projected);
            if d < 1.1 && edge.is_none_or(|(_, best)| d < best) {
                edge = Some((projected, d));
            }
        }
        corner.or(edge).map_or(point, |(snapped, _)| snapped)
    }
}

fn bucket([x, y]: [f64; 2]) -> (i64, i64) {
    ((x / 4.0).floor() as i64, (y / 4.0).floor() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_near_a_wall_lands_on_it_and_one_near_a_corner_lands_on_the_corner() {
        let outlines = Outlines::new(&[vec![vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0], [0.0, 0.0]]]]);

        assert_eq!(outlines.snap([5.0, 0.4]), [5.0, 0.0]);
        assert_eq!(outlines.snap([9.8, 9.9]), [10.0, 10.0]);
        assert_eq!(outlines.snap([5.0, 3.0]), [5.0, 3.0]);
    }
}
