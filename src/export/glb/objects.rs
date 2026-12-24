use crate::mesh::Footprint;
use std::collections::BTreeMap;

pub const WALL_REACH: f32 = 1.5;

pub type Split = (Vec<[u32; 3]>, BTreeMap<usize, Vec<[u32; 3]>>);

pub struct Footprints<'a> {
    rings: Vec<&'a [[f32; 2]]>,
    boxes: Vec<([f32; 2], [f32; 2])>,
}

impl<'a> Footprints<'a> {
    pub fn new(footprints: &'a [Footprint]) -> Self {
        let rings: Vec<&[[f32; 2]]> = footprints.iter().map(|footprint| footprint.ring.as_slice()).collect();
        let boxes = rings
            .iter()
            .map(|ring| {
                ring.iter().fold(([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]), |(low, high), point| {
                    ([low[0].min(point[0]), low[1].min(point[1])], [high[0].max(point[0]), high[1].max(point[1])])
                })
            })
            .collect();
        Footprints { rings, boxes }
    }

    fn owner(&self, [x, y]: [f32; 2], reach: f32) -> Option<usize> {
        let near = |index: usize, margin: f32| {
            let (low, high) = self.boxes[index];
            x >= low[0] - margin && x <= high[0] + margin && y >= low[1] - margin && y <= high[1] + margin
        };
        (0..self.rings.len())
            .find(|&index| near(index, 0.0) && encloses(self.rings[index], x, y))
            .or_else(|| {
                (0..self.rings.len())
                    .filter(|&index| reach > 0.0 && near(index, reach))
                    .map(|index| (index, distance_to(self.rings[index], [x, y])))
                    .filter(|&(_, distance)| distance <= reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(index, _)| index)
            })
    }

    pub fn split(&self, triangles: &[[u32; 3]], positions: &[[f32; 3]], reach: f32) -> Split {
        let mut rest = Vec::new();
        let mut owned: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
        for &triangle in triangles {
            let corners = triangle.map(|vertex| positions[vertex as usize]);
            let middle = [0, 1].map(|k| (corners[0][k] + corners[1][k] + corners[2][k]) / 3.0);
            match self.owner(middle, reach) {
                Some(building) => owned.entry(building).or_default().push(triangle),
                None => rest.push(triangle),
            }
        }
        (rest, owned)
    }
}

fn encloses(ring: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut inside = false;
    for (index, &[ax, ay]) in ring.iter().enumerate() {
        let [bx, by] = ring[(index + ring.len() - 1) % ring.len()];
        if (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax) {
            inside = !inside;
        }
    }
    inside
}

fn distance_to(ring: &[[f32; 2]], point: [f32; 2]) -> f32 {
    ring.windows(2)
        .map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            let share = if length > 0.0 {
                (((point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (from[0] + along[0] * share - point[0]).hypot(from[1] + along[1] * share - point[1])
        })
        .fold(f32::INFINITY, f32::min)
}
