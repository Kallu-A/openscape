use crate::geo::grid::Grid;
use rayon::prelude::*;
use std::collections::{HashMap, VecDeque};

type Plane = [f64; 3];

const SIDES: [(i64, i64); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const AROUND: [(i64, i64); 9] = [
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, -1),
    (0, 0),
    (0, 1),
    (1, -1),
    (1, 0),
    (1, 1),
];
const REFITS: usize = 4;
const SETTLING_ROUNDS: usize = 3;
const LOWEST_STACK: f64 = 1.2;
const SMALLEST_STACK: usize = 2;
const LARGEST_STACK: usize = 8;
const LONGEST_STACK: f64 = 2.0;
const ROOF_AREA_PER_STACK: f64 = 40.0;
const MOST_STACKS: usize = 8;

pub struct Chimney {
    pub low: [f64; 2],
    pub high: [f64; 2],
    pub base: f64,
    pub top: f64,
}

#[derive(Clone, Default)]
pub struct RoofPlanes {
    pub planes: Vec<Plane>,
    pub labeled: Vec<([f64; 2], usize)>,
}

pub fn flatten(surface: &mut Grid, buildings: &Grid, count: usize) -> (Vec<Chimney>, Vec<RoofPlanes>) {
    let step = surface.cell_size();
    let mut roofs: Vec<Vec<[f64; 3]>> = vec![Vec::new(); count];
    for (x, y) in buildings.cell_centers() {
        let building = buildings.at(x, y);
        if !building.is_nan() {
            roofs[building as usize].push([x, y, surface.at(x, y)]);
        }
    }
    let flattened_roofs: Vec<(Vec<[f64; 3]>, Vec<Chimney>, RoofPlanes)> =
        roofs.par_iter().map(|roof| flattened(roof, step)).collect();
    let mut chimneys = Vec::new();
    let mut planes = Vec::with_capacity(count);
    for (cells, found, roof_planes) in flattened_roofs {
        for [x, y, z] in cells {
            surface.set(x, y, z);
        }
        chimneys.extend(found);
        planes.push(roof_planes);
    }
    (chimneys, planes)
}

fn flattened(cells: &[[f64; 3]], step: f64) -> (Vec<[f64; 3]>, Vec<Chimney>, RoofPlanes) {
    let Some(&[origin_x, origin_y, _]) = cells.first() else {
        return (Vec::new(), Vec::new(), RoofPlanes::default());
    };
    let local: Vec<[f64; 3]> = cells
        .iter()
        .map(|&[x, y, z]| [x - origin_x, y - origin_y, z])
        .collect();
    let places: HashMap<(i64, i64), usize> = local
        .iter()
        .enumerate()
        .map(|(index, &[x, y, _])| {
            (
                ((x / step).round() as i64, (y / step).round() as i64),
                index,
            )
        })
        .collect();
    let place_of = |[x, y, _]: [f64; 3]| ((x / step).round() as i64, (y / step).round() as i64);
    let neighbor = |index: usize, (dx, dy): (i64, i64)| {
        let (column, row) = place_of(local[index]);
        places.get(&(column + dx, row + dy)).copied()
    };

    let (planes, labels) = find_regions(&local, &neighbor);

    let plane_below = |index: usize| {
        (1..=3i64).find_map(|reach| {
            (-reach..=reach)
                .flat_map(|dx| (-reach..=reach).map(move |dy| (dx, dy)))
                .filter(|&(dx, dy)| dx.abs().max(dy.abs()) == reach)
                .find_map(|side| neighbor(index, side).and_then(|other| labels[other]))
                .map(|plane| height(planes[plane], local[index]))
        })
    };
    let rising: Vec<Option<f64>> = (0..local.len())
        .map(|index| {
            let z = local[index][2];
            labels[index]
                .is_none()
                .then(|| plane_below(index))
                .flatten()
                .filter(|under| (0.8..5.0).contains(&(z - under)))
        })
        .collect();
    let mut in_chimney = vec![false; local.len()];
    let mut seen = vec![false; local.len()];
    let mut chimneys = Vec::new();
    for start in 0..local.len() {
        if seen[start] || rising[start].is_none() {
            continue;
        }
        let cluster = grow(start, &mut seen, &neighbor, |index| rising[index].is_some());
        let stands_out = cluster.iter().all(|&index| {
            SIDES.iter().all(|&side| match neighbor(index, side) {
                None => true,
                Some(other) => rising[other].is_some() || local[other][2] < local[index][2] - 0.8,
            })
        });
        if cluster.len() > 16 || !stands_out {
            continue;
        }
        let half = step / 2.0;
        let mut chimney = Chimney {
            low: [f64::INFINITY; 2],
            high: [f64::NEG_INFINITY; 2],
            base: f64::INFINITY,
            top: f64::NEG_INFINITY,
        };
        for &index in &cluster {
            in_chimney[index] = true;
            let [x, y, z] = cells[index];
            chimney.low = [chimney.low[0].min(x - half), chimney.low[1].min(y - half)];
            chimney.high = [chimney.high[0].max(x + half), chimney.high[1].max(y + half)];
            chimney.base = chimney.base.min(rising[index].unwrap_or(z));
            chimney.top = chimney.top.max(z);
        }
        let longest = (chimney.high[0] - chimney.low[0]).max(chimney.high[1] - chimney.low[1]);
        let stack = (SMALLEST_STACK..=LARGEST_STACK).contains(&cluster.len())
            && longest <= LONGEST_STACK
            && chimney.top - chimney.base >= LOWEST_STACK;
        if stack {
            chimneys.push(chimney);
        }
    }
    chimneys.sort_by(|a, b| (b.top - b.base).total_cmp(&(a.top - a.base)));
    let roof_area = local.len() as f64 * step * step;
    chimneys.truncate(((roof_area / ROOF_AREA_PER_STACK).ceil() as usize).clamp(1, MOST_STACKS));

    let flat: Vec<[f64; 3]> = (0..local.len())
        .map(|index| {
            let cell = local[index];
            let z = cell[2];
            if in_chimney[index] {
                return [cells[index][0], cells[index][1], rising[index].unwrap_or(z)];
            }
            let on_plane = match labels[index] {
                Some(plane) => Some(height(planes[plane], cell)),
                None => SIDES
                    .iter()
                    .filter_map(|&side| neighbor(index, side).and_then(|other| labels[other]))
                    .map(|plane| height(planes[plane], cell))
                    .filter(|roof| (roof - z).abs() < 0.4)
                    .min_by(|a, b| (a - z).abs().total_cmp(&(b - z).abs())),
            };
            let roof = on_plane.unwrap_or_else(|| {
                let mut nearby: Vec<f64> = (-1..=1)
                    .flat_map(|dx| (-1..=1).map(move |dy| (dx, dy)))
                    .filter_map(|side| neighbor(index, side))
                    .map(|other| local[other][2])
                    .collect();
                nearby.sort_by(f64::total_cmp);
                nearby[nearby.len() / 2]
            });
            [cells[index][0], cells[index][1], roof]
        })
        .collect();
    let roof_planes = RoofPlanes {
        planes: planes.iter().map(|&[a, b, c]| [a, b, c - a * origin_x - b * origin_y]).collect(),
        labeled: (0..local.len())
            .filter(|&index| !in_chimney[index])
            .filter_map(|index| labels[index].map(|plane| ([cells[index][0], cells[index][1]], plane)))
            .collect(),
    };
    (flat, chimneys, roof_planes)
}

fn find_regions(
    cells: &[[f64; 3]],
    neighbor: &dyn Fn(usize, (i64, i64)) -> Option<usize>,
) -> (Vec<Plane>, Vec<Option<usize>>) {
    let minimum = (cells.len() / 50).max(12);
    let mut labels: Vec<Option<usize>> = vec![None; cells.len()];
    let mut planes = Vec::new();
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64 ^ cells.len() as u64;
    let mut random = |bound: usize| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % bound
    };
    let fits = |plane: Plane, cell: [f64; 3]| (height(plane, cell) - cell[2]).abs() < 0.25;
    let mut misses = 0;

    while planes.len() < 12 && misses < 3 {
        let free: Vec<usize> = (0..cells.len())
            .filter(|&index| labels[index].is_none())
            .collect();
        if free.len() < minimum {
            break;
        }
        let mut best: Option<(Plane, usize)> = None;
        for _ in 0..100 {
            let picked = [0, 1, 2].map(|_| cells[free[random(free.len())]]);
            let Some(plane) = plane_through(picked).filter(|plane| gentle(*plane)) else {
                continue;
            };
            let support = free
                .iter()
                .filter(|&&index| fits(plane, cells[index]))
                .count();
            if best.is_none_or(|(_, most)| support > most) {
                best = Some((plane, support));
            }
        }
        let Some((rough, _)) = best.filter(|&(_, support)| support >= minimum) else {
            break;
        };

        let free_and_fitting = |index: usize, plane: Plane, labels: &[Option<usize>]| {
            labels[index].is_none() && fits(plane, cells[index])
        };
        let mut largest: Vec<usize> = Vec::new();
        let mut seen = vec![false; cells.len()];
        for &start in &free {
            if seen[start] || !free_and_fitting(start, rough, &labels) {
                continue;
            }
            let region = grow(start, &mut seen, neighbor, |index| {
                free_and_fitting(index, rough, &labels)
            });
            if region.len() > largest.len() {
                largest = region;
            }
        }
        if largest.len() < minimum {
            misses += 1;
            continue;
        }

        let fit = |region: &[usize], fallback: Plane| {
            let members: Vec<[f64; 3]> = region.iter().map(|&index| cells[index]).collect();
            least_squares(&members)
                .filter(|plane| gentle(*plane))
                .unwrap_or(fallback)
        };
        let mut plane = fit(&largest, rough);
        let mut in_region = vec![false; cells.len()];
        for &index in &largest {
            in_region[index] = true;
        }
        let mut region = largest;
        for _ in 0..REFITS {
            let mut seen = vec![false; cells.len()];
            let grown = grow(region[0], &mut seen, neighbor, |index| {
                in_region[index] || free_and_fitting(index, plane, &labels)
            });
            plane = fit(&grown, plane);
            let settled = grown.len() == region.len();
            for &index in &grown {
                in_region[index] = true;
            }
            region = grown;
            if settled {
                break;
            }
        }
        let label = planes.len();
        for index in region {
            labels[index] = Some(label);
        }
        planes.push(plane);
    }
    settle(cells, neighbor, &mut planes, &mut labels);
    (planes, labels)
}

fn settle(
    cells: &[[f64; 3]],
    neighbor: &dyn Fn(usize, (i64, i64)) -> Option<usize>,
    planes: &mut [Plane],
    labels: &mut [Option<usize>],
) {
    let residual = |plane: Plane, cell: [f64; 3]| (height(plane, cell) - cell[2]).abs();
    for _ in 0..SETTLING_ROUNDS {
        for index in 0..cells.len() {
            let Some(own) = labels[index] else {
                continue;
            };
            let closest = AROUND
                .iter()
                .filter_map(|&side| neighbor(index, side).and_then(|other| labels[other]))
                .min_by(|&a, &b| {
                    residual(planes[a], cells[index]).total_cmp(&residual(planes[b], cells[index]))
                })
                .unwrap_or(own);
            labels[index] = Some(closest);
        }
        for (label, plane) in planes.iter_mut().enumerate() {
            let members: Vec<[f64; 3]> = (0..cells.len())
                .filter(|&index| labels[index] == Some(label))
                .map(|index| cells[index])
                .collect();
            if let Some(refit) = least_squares(&members).filter(|refit| gentle(*refit)) {
                *plane = refit;
            }
        }
    }
}

fn grow(
    start: usize,
    seen: &mut [bool],
    neighbor: &dyn Fn(usize, (i64, i64)) -> Option<usize>,
    belongs: impl Fn(usize) -> bool,
) -> Vec<usize> {
    let mut region = Vec::new();
    let mut queue = VecDeque::from([start]);
    seen[start] = true;
    while let Some(index) = queue.pop_front() {
        region.push(index);
        for side in SIDES {
            if let Some(next) = neighbor(index, side)
                && !seen[next]
                && belongs(next)
            {
                seen[next] = true;
                queue.push_back(next);
            }
        }
    }
    region
}

fn height([a, b, c]: Plane, [x, y, _]: [f64; 3]) -> f64 {
    a * x + b * y + c
}

fn gentle([a, b, _]: Plane) -> bool {
    a.hypot(b) <= 2.0
}

fn plane_through([p, q, r]: [[f64; 3]; 3]) -> Option<Plane> {
    let u = [q[0] - p[0], q[1] - p[1], q[2] - p[2]];
    let v = [r[0] - p[0], r[1] - p[1], r[2] - p[2]];
    let normal = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    if normal[2].abs() < 1e-6 {
        return None;
    }
    let a = -normal[0] / normal[2];
    let b = -normal[1] / normal[2];
    Some([a, b, p[2] - a * p[0] - b * p[1]])
}

fn least_squares(cells: &[[f64; 3]]) -> Option<Plane> {
    let mut sums = [0.0; 9];
    for &[x, y, z] in cells {
        sums[0] += x * x;
        sums[1] += x * y;
        sums[2] += x;
        sums[3] += y * y;
        sums[4] += y;
        sums[5] += 1.0;
        sums[6] += x * z;
        sums[7] += y * z;
        sums[8] += z;
    }
    let [xx, xy, x, yy, y, n, xz, yz, z] = sums;
    let determinant = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let system = [[xx, xy, x], [xy, yy, y], [x, y, n]];
    let whole = determinant(system);
    if whole.abs() < 1e-9 {
        return None;
    }
    let solve = |column: usize| {
        let mut replaced = system;
        for (row, value) in [xz, yz, z].into_iter().enumerate() {
            replaced[row][column] = value;
        }
        determinant(replaced) / whole
    };
    Some([solve(0), solve(1), solve(2)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::area::Area;

    fn roof_of(height: impl Fn(f64, f64) -> f64) -> (Grid, Vec<Chimney>) {
        let area = Area::around(0.0, 0.0, 10.0);
        let mut surface = Grid::new(&area, 0.5);
        let mut buildings = Grid::new(&area, 0.5);
        let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
        for (x, y) in cells {
            if x.abs() < 5.0 && y.abs() < 5.0 {
                surface.set(x, y, height(x, y));
                buildings.set(x, y, 0.0);
            } else {
                surface.set(x, y, 0.0);
            }
        }
        let (chimneys, _) = flatten(&mut surface, &buildings, 1);
        (surface, chimneys)
    }

    #[test]
    fn a_noisy_gable_roof_comes_out_as_two_flat_slopes() {
        let (surface, chimneys) = roof_of(|x, y| {
            let noise = ((x * 12.9898 + y * 78.233).sin() * 43758.5453).fract() * 0.2;
            10.0 + 0.5 * (5.0 - x.abs()) + noise
        });

        let [near, middle, far] = [1.25, 2.25, 3.25].map(|x| surface.at(x, 1.25));
        assert!(
            (near + far - 2.0 * middle).abs() < 0.01,
            "slope not flat: {near} {middle} {far}"
        );
        assert!(
            (near - far - 1.0).abs() < 0.05,
            "slope not 0.5: {near} {far}"
        );
        let [left, right] = [-2.25, 2.25].map(|x| surface.at(x, -3.75));
        assert!(
            (left - right).abs() < 0.05,
            "the two slopes differ: left {left}, right {right}"
        );
        assert!(chimneys.is_empty());
    }

    #[test]
    fn two_roof_levels_keep_their_own_height_and_a_chimney_becomes_a_block_on_a_flat_roof() {
        let (surface, chimneys) = roof_of(|x, y| {
            if (x == 2.25 || x == 2.75) && y == 2.25 {
                10.0
            } else if x < 0.0 {
                12.0
            } else {
                8.0
            }
        });

        assert!((surface.at(-0.25, 0.25) - 12.0).abs() < 0.01);
        assert!((surface.at(0.25, 0.25) - 8.0).abs() < 0.01);
        assert!((surface.at(2.25, 2.25) - 8.0).abs() < 0.01);
        assert_eq!(chimneys.len(), 1);
        assert!((chimneys[0].top - 10.0).abs() < 0.01 && (chimneys[0].base - 8.0).abs() < 0.01);
        assert!(
            (chimneys[0].low[0] - 2.0).abs() < 0.01 && (chimneys[0].high[1] - 2.5).abs() < 0.01
        );
    }

    #[test]
    fn dormers_and_vent_pipes_melt_into_the_roof_and_only_a_tall_stack_stays() {
        let (surface, chimneys) = roof_of(|x, y| {
            let stack = (x == -2.25 || x == -1.75) && (y == -2.25 || y == -1.75);
            let vent = (x == 2.25 || x == 3.25) && y == 3.25;
            let dormer = (0.5..2.0).contains(&x) && (-3.0..-2.0).contains(&y);
            if stack {
                10.0
            } else if vent {
                9.5
            } else if dormer {
                8.9
            } else {
                8.0
            }
        });

        assert_eq!(chimneys.len(), 1);
        assert!((chimneys[0].top - 10.0).abs() < 0.01);
        assert!((surface.at(2.25, 3.25) - 8.0).abs() < 0.01);
        assert!((surface.at(1.25, -2.25) - 8.0).abs() < 0.01);
    }
}
