use crate::grid::Grid;

type Plane = [f64; 3];

pub fn flatten(surface: &mut Grid, buildings: &Grid, count: usize) {
    let mut roofs: Vec<Vec<[f64; 3]>> = vec![Vec::new(); count];
    for (x, y) in buildings.cell_centers() {
        let building = buildings.at(x, y);
        if !building.is_nan() {
            roofs[building as usize].push([x, y, surface.at(x, y)]);
        }
    }
    for roof in &roofs {
        for [x, y, z] in flattened(roof) {
            surface.set(x, y, z);
        }
    }
}

fn flattened(cells: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let Some(&[origin_x, origin_y, _]) = cells.first() else {
        return Vec::new();
    };
    let local: Vec<[f64; 3]> = cells.iter().map(|&[x, y, z]| [x - origin_x, y - origin_y, z]).collect();
    let planes = find_planes(&local);
    local
        .iter()
        .zip(cells)
        .map(|(&cell, &[x, y, z])| {
            let closest = planes
                .iter()
                .map(|&plane| height(plane, cell))
                .min_by(|a, b| (a - z).abs().total_cmp(&(b - z).abs()));
            match closest {
                Some(roof) if (roof - z).abs() < 0.4 => [x, y, roof],
                _ => [x, y, z],
            }
        })
        .collect()
}

fn find_planes(cells: &[[f64; 3]]) -> Vec<Plane> {
    let minimum = (cells.len() / 20).max(12);
    let mut remaining: Vec<[f64; 3]> = cells.to_vec();
    let mut planes = Vec::new();
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64 ^ cells.len() as u64;
    let mut random = |bound: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % bound
    };
    let fits = |plane: Plane, cell: [f64; 3]| (height(plane, cell) - cell[2]).abs() < 0.25;

    while planes.len() < 6 && remaining.len() >= minimum {
        let mut best: Option<(Plane, usize)> = None;
        for _ in 0..100 {
            let picked = [0, 1, 2].map(|_| remaining[random(remaining.len())]);
            let Some(plane) = plane_through(picked).filter(|plane| gentle(*plane)) else {
                continue;
            };
            let support = remaining.iter().filter(|&&cell| fits(plane, cell)).count();
            if best.is_none_or(|(_, most)| support > most) {
                best = Some((plane, support));
            }
        }
        let Some((rough, _)) = best.filter(|&(_, support)| support >= minimum) else {
            break;
        };
        let inliers: Vec<[f64; 3]> = remaining.iter().copied().filter(|&cell| fits(rough, cell)).collect();
        let plane = least_squares(&inliers).filter(|plane| gentle(*plane)).unwrap_or(rough);
        remaining.retain(|&cell| !fits(plane, cell) && !fits(rough, cell));
        planes.push(plane);
    }
    planes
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
    let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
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
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1]) - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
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
    use crate::scene::Area;

    #[test]
    fn a_noisy_gable_roof_comes_out_as_two_flat_slopes() {
        let area = Area::around(0.0, 0.0, 10.0);
        let mut surface = Grid::new(&area, 0.5);
        let mut buildings = Grid::new(&area, 0.5);
        let cells: Vec<(f64, f64)> = surface.cell_centers().collect();
        for (x, y) in cells {
            if x.abs() < 5.0 && y.abs() < 5.0 {
                let noise = ((x * 12.9898 + y * 78.233).sin() * 43758.5453).fract() * 0.2;
                surface.set(x, y, 10.0 + 0.5 * (5.0 - x.abs()) + noise);
                buildings.set(x, y, 0.0);
            } else {
                surface.set(x, y, 0.0);
            }
        }

        flatten(&mut surface, &buildings, 1);

        let [near, middle, far] = [1.25, 2.25, 3.25].map(|x| surface.at(x, 1.25));
        assert!((near + far - 2.0 * middle).abs() < 0.01);
        assert!((near - far - 1.0).abs() < 0.05);
        let [left, right] = [-2.25, 2.25].map(|x| surface.at(x, -3.75));
        assert!((left - right).abs() < 0.05);
    }
}
