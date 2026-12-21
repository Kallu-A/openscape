use crate::relief::Relief;
use std::collections::{HashMap, HashSet};

const RAISED: f64 = 3.0;
const STRAIGHTNESS: f64 = 0.3;
const SHORTEST_EDGE: f64 = 2.0;
const WALL_DROP: f64 = 2.0;
const DROP_PROBE: f64 = 1.0;

pub(super) fn traced(relief: &Relief) -> Vec<[[f64; 2]; 2]> {
    let surface = &relief.surface;
    let (columns, rows, cell) = (surface.columns(), surface.rows(), surface.cell_size());
    let centers: Vec<(f64, f64)> = surface.cell_centers().collect();
    let raised: Vec<bool> = centers
        .iter()
        .map(|&(x, y)| surface.at(x, y) - relief.ground.smooth_at(x, y) > RAISED)
        .collect();
    let crossing = |id: usize| {
        let node = id / 2;
        let other = if id.is_multiple_of(2) { node + 1 } else { node + columns };
        raised[node] != raised[other]
    };
    let point = |id: usize| {
        let (x, y) = centers[id / 2];
        if id.is_multiple_of(2) {
            [x + cell / 2.0, y]
        } else {
            [x, y + cell / 2.0]
        }
    };

    let mut links: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut link = |a: usize, b: usize| {
        links.entry(a).or_default().push(b);
        links.entry(b).or_default().push(a);
    };
    for row in 0..rows.saturating_sub(1) {
        for column in 0..columns.saturating_sub(1) {
            let node = row * columns + column;
            let sides = [2 * node, 2 * (node + 1) + 1, 2 * (node + columns), 2 * node + 1];
            let crossed: Vec<usize> = sides.into_iter().filter(|&id| crossing(id)).collect();
            match crossed[..] {
                [a, b] => link(a, b),
                [bottom, right, top, left] => {
                    link(bottom, left);
                    link(top, right);
                }
                _ => {}
            }
        }
    }

    let mut visited: HashSet<usize> = HashSet::new();
    let mut starts: Vec<usize> = links
        .iter()
        .filter(|(_, next)| next.len() == 1)
        .map(|(&id, _)| id)
        .collect();
    starts.sort_unstable();
    let mut rest: Vec<usize> = links.keys().copied().collect();
    rest.sort_unstable();
    starts.extend(rest);

    let mut edges = Vec::new();
    for start in starts {
        if visited.contains(&start) {
            continue;
        }
        let mut chain = vec![start];
        visited.insert(start);
        let mut current = start;
        while let Some(&next) = links[&current].iter().find(|&&next| !visited.contains(&next)) {
            visited.insert(next);
            chain.push(next);
            current = next;
        }
        if links[&current].contains(&start) && chain.len() > 2 {
            chain.push(start);
        }
        let points: Vec<[f64; 2]> = chain.into_iter().map(point).collect();
        for pair in simplified(&points, STRAIGHTNESS).windows(2) {
            let [a, b] = [pair[0], pair[1]];
            if length(a, b) >= SHORTEST_EDGE && drops_across(relief, a, b) {
                edges.push([a, b]);
            }
        }
    }
    edges
}

fn drops_across(relief: &Relief, a: [f64; 2], b: [f64; 2]) -> bool {
    let span = length(a, b);
    let normal = [-(b[1] - a[1]) / span, (b[0] - a[0]) / span];
    [0.25, 0.5, 0.75]
        .into_iter()
        .filter(|&share| {
            let [x, y] = [a[0] + (b[0] - a[0]) * share, a[1] + (b[1] - a[1]) * share];
            let one_side = relief.surface.at(x + normal[0] * DROP_PROBE, y + normal[1] * DROP_PROBE);
            let other_side = relief.surface.at(x - normal[0] * DROP_PROBE, y - normal[1] * DROP_PROBE);
            (one_side - other_side).abs() > WALL_DROP
        })
        .count()
        >= 2
}

fn simplified(points: &[[f64; 2]], tolerance: f64) -> Vec<[f64; 2]> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let (first, last) = (points[0], points[points.len() - 1]);
    let (farthest, distance) = points[1..points.len() - 1]
        .iter()
        .enumerate()
        .map(|(index, &point)| (index + 1, off_line(point, first, last)))
        .fold((0, 0.0), |best, candidate| if candidate.1 > best.1 { candidate } else { best });
    if distance <= tolerance {
        return vec![first, last];
    }
    let mut head = simplified(&points[..=farthest], tolerance);
    head.pop();
    head.extend(simplified(&points[farthest..], tolerance));
    head
}

fn off_line(point: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let span = length(a, b);
    if span == 0.0 {
        return length(point, a);
    }
    ((b[0] - a[0]) * (a[1] - point[1]) - (a[0] - point[0]) * (b[1] - a[1])).abs() / span
}

fn length(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}
