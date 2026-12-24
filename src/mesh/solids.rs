use super::roof_covers;
use super::walls::{INNER_FACADE_FLOORS, Layout, Piece, Shades, fitted_bay, lay, storeys};
use super::{Mesh, local};
use crate::buildings::Building;
use crate::buildings::facades::{Openings, Style};
use crate::geo::area::Area;
use crate::geo::geometry::bounds;
use crate::photo::sunlight;
use crate::relief::Relief;
use crate::relief::roofing::Roofing;
use spade::{ConstrainedDelaunayTriangulation, Point2, Triangulation};
use std::collections::{HashMap, VecDeque};

const SMALLEST_ROOF: usize = 4;
const EDGE_STEP: f64 = 1.0;
const CLEAR_OF_EDGE: f64 = 0.2;
const CLEAR_OF_RIDGE: f64 = 0.3;
const ROOF_REACH: f64 = 1.0;
const RAISED: f64 = 2.5;
const OVERHANG: f64 = 1.5;
const NEIGHBOR_PROBE: f64 = 0.6;
const LOWEST_WALL: f64 = 0.3;
const FLAT_ROOF: f64 = 0.05;
const STEEP_ROOF: f64 = 1.2;
const WALL_SLOPE: f64 = 6.0;
const RIDGE_MATCH: f64 = 0.5;
const SHORTEST_RIDGE_CELLS: usize = 3;
const PARALLEL_PLANES: f64 = 0.05;
const RIDGE_INSIDE: f64 = 0.15;
const STREET_FACADE: f64 = 4.0;
const NARROWEST_WINDOWED_WALL: f64 = 1.8;

pub(super) fn standing(relief: &Relief, buildings: &[Building]) -> Vec<bool> {
    let mut cells = vec![0usize; buildings.len()];
    for (x, y) in relief.buildings.cell_centers() {
        let building = relief.buildings.at(x, y);
        if !building.is_nan() {
            cells[building as usize] += 1;
        }
    }
    cells
        .iter()
        .zip(buildings)
        .map(|(&count, building)| count >= SMALLEST_ROOF && !building.rings.is_empty())
        .collect()
}

pub(super) fn overhangs(relief: &Relief, standing: &[bool]) -> Vec<bool> {
    let surface = &relief.surface;
    let (columns, rows) = (surface.columns(), surface.rows());
    let centers: Vec<(f64, f64)> = surface.cell_centers().collect();
    let solid = |index: usize| {
        let (x, y) = centers[index];
        let building = relief.buildings.at(x, y);
        !building.is_nan() && standing[building as usize]
    };
    let reach = (OVERHANG / surface.cell_size()).round() as usize;
    let mut distance = vec![usize::MAX; centers.len()];
    let mut queue: VecDeque<usize> = (0..centers.len()).filter(|&index| solid(index)).collect();
    for &index in &queue {
        distance[index] = 0;
    }
    while let Some(index) = queue.pop_front() {
        if distance[index] >= reach {
            continue;
        }
        let (column, row) = (index % columns, index / columns);
        let neighbors = [
            (column > 0).then(|| index - 1),
            (column + 1 < columns).then(|| index + 1),
            (row > 0).then(|| index - columns),
            (row + 1 < rows).then(|| index + columns),
        ];
        for next in neighbors.into_iter().flatten() {
            if distance[next] == usize::MAX {
                distance[next] = distance[index] + 1;
                queue.push_back(next);
            }
        }
    }
    (0..centers.len())
        .map(|index| {
            let (x, y) = centers[index];
            distance[index] > 0 && distance[index] != usize::MAX && surface.at(x, y) - relief.ground.smooth_at(x, y) > RAISED
        })
        .collect()
}

pub(super) struct Solids<'a> {
    pub(super) relief: &'a Relief,
    pub(super) buildings: &'a [Building],
    pub(super) styles: &'a [Style],
    pub(super) bases: &'a [f64],
    pub(super) roofings: &'a [Option<(Roofing, [f64; 3])>],
    pub(super) area: &'a Area,
    pub(super) origin: [f64; 3],
    pub(super) roof_textures: bool,
}

struct Ring {
    points: Vec<[f64; 2]>,
    tops: Vec<f64>,
    corners: Vec<usize>,
}

impl Solids<'_> {
    pub(super) fn add(&self, mesh: &mut Mesh, index: usize, fallback_top: f64) {
        let base = if self.bases[index].is_finite() { self.bases[index] } else { self.relief.lowest };
        let outlines: Vec<Vec<[f64; 2]>> = self.buildings[index]
            .rings
            .iter()
            .map(|ring| clipped(ring, self.area))
            .filter(|ring| ring.len() >= 3)
            .collect();
        if outlines.is_empty() {
            return;
        }
        let roof = Roof::new(self.relief, index as f64, &outlines, fallback_top);
        let rings: Vec<Ring> = outlines
            .iter()
            .enumerate()
            .map(|(position, outline)| {
                let hole = outlines
                    .iter()
                    .enumerate()
                    .filter(|&(other, ring)| other != position && encircles(ring, outline[0]))
                    .count()
                    % 2
                    == 1;
                let mut outline = outline.clone();
                if (signed_area(&outline) > 0.0) == hole {
                    outline.reverse();
                }
                densified(&outline, &roof)
            })
            .collect();
        self.add_roof(mesh, index, &rings, &outlines, &roof);
        self.add_walls(mesh, index, &rings, base);
    }

    fn add_roof(&self, mesh: &mut Mesh, index: usize, rings: &[Ring], outlines: &[Vec<[f64; 2]>], roof: &Roof) {
        let mut triangulation: ConstrainedDelaunayTriangulation<Point2<f64>> = ConstrainedDelaunayTriangulation::new();
        let mut heights: HashMap<usize, f64> = HashMap::new();
        let mut place = |triangulation: &mut ConstrainedDelaunayTriangulation<Point2<f64>>, [x, y]: [f64; 2], top: f64| {
            let handle = triangulation.insert(Point2::new(x, y)).ok()?;
            heights.insert(handle.index(), top);
            Some(handle)
        };
        for ring in rings {
            let handles: Vec<_> = ring.points.iter().zip(&ring.tops).filter_map(|(&point, &top)| place(&mut triangulation, point, top)).collect();
            for (position, &from) in handles.iter().enumerate() {
                let to = handles[(position + 1) % handles.len()];
                if from != to && triangulation.can_add_constraint(from, to) {
                    triangulation.add_constraint(from, to);
                }
            }
        }
        let ridges: Vec<[[f64; 2]; 2]> = roof.ridges().into_iter().filter_map(|ridge| kept_inside(ridge, outlines, rings)).collect();
        for &[from, to] in &ridges {
            let ends = [from, to].map(|point| place(&mut triangulation, point, roof.height(point[0], point[1])));
            if let [Some(start), Some(end)] = ends
                && start != end
                && triangulation.can_add_constraint(start, end)
            {
                triangulation.add_constraint(start, end);
            }
        }
        let (low, high) = bounds(outlines);
        for (x, y) in self.relief.buildings.cell_centers_between(low, high).collect::<Vec<_>>() {
            let clear = self.relief.buildings.at(x, y) == index as f64
                && inside(outlines, [x, y])
                && rings.iter().all(|ring| distance_to_line(&ring.points, [x, y], true) >= CLEAR_OF_EDGE)
                && ridges.iter().all(|ridge| distance_to_line(ridge, [x, y], false) >= CLEAR_OF_RIDGE);
            if clear {
                place(&mut triangulation, [x, y], roof.height(x, y));
            }
        }

        let tint_of = self.roofings.get(index).copied().flatten();
        let mut photo_vertex: HashMap<usize, u32> = HashMap::new();
        for face in triangulation.inner_faces() {
            let vertices = face.vertices();
            let corners = vertices.map(|vertex| {
                let position = vertex.position();
                let top = heights.get(&vertex.fix().index()).copied().unwrap_or_else(|| roof.height(position.x, position.y));
                [position.x, position.y, top]
            });
            let middle = [0, 1].map(|axis| corners.iter().map(|corner| corner[axis]).sum::<f64>() / 3.0);
            if !inside(outlines, middle) {
                continue;
            }
            let slope = slope_of(corners);
            let steepness = slope.map_or(f64::INFINITY, |[east, north]| east.hypot(north));
            if steepness > WALL_SLOPE {
                self.add_inner_wall(mesh, index, corners, slope);
                continue;
            }
            let covered = (self.roof_textures || steepness > STEEP_ROOF).then_some(tint_of).flatten();
            match covered {
                Some((roofing, tint)) => {
                    let facing = slope.filter(|_| steepness > FLAT_ROOF).map(|[east, north]| [-east / steepness, -north / steepness]);
                    let shade = [sunlight(facing) as f32; 3];
                    roof_covers::add_roof_polygon(mesh, roofing, tint, &corners, &[shade; 3], slope.unwrap_or([0.0, 0.0]), self.origin);
                }
                None => {
                    let triangle = [0, 1, 2].map(|corner| {
                        *photo_vertex
                            .entry(vertices[corner].fix().index())
                            .or_insert_with(|| self.photo_vertex(mesh, corners[corner]))
                    });
                    mesh.ground_triangles.push(triangle);
                }
            }
        }
    }

    fn add_inner_wall(&self, mesh: &mut Mesh, index: usize, corners: [[f64; 3]; 3], slope: Option<[f64; 2]>) {
        let style = &self.styles[index];
        let base = if self.bases[index].is_finite() { self.bases[index] } else { self.relief.lowest };
        let facing = slope.map(|[east, north]| {
            let length = east.hypot(north);
            [-east / length, -north / length]
        });
        let heights = corners.map(|corner| corner[2]);
        let rise = heights.iter().copied().fold(f64::NEG_INFINITY, f64::max) - heights.iter().copied().fold(f64::INFINITY, f64::min);
        let look = if rise >= INNER_FACADE_FLOORS * style.floor_height {
            style.look
        } else {
            style.look.with_openings(Openings::Blind)
        };
        let middle = [0, 1].map(|axis| corners.iter().map(|corner| corner[axis]).sum::<f64>() / 3.0);
        let color = self.relief.facade_at(middle[0], middle[1]).map(|channel| channel * sunlight(facing) * style.tint);
        let layout = Layout {
            start: [self.origin[0], self.origin[1]],
            along: facing.map_or([1.0, 0.0], |[east, north]| [-north, east]),
            bay_width: style.bay_width,
            floor_height: style.floor_height,
            base,
            narrow: false,
        };
        lay(mesh, vec![Piece { look, polygon: corners.to_vec(), color, bottom: base }], &layout, self.origin);
    }

    fn photo_vertex(&self, mesh: &mut Mesh, corner: [f64; 3]) -> u32 {
        let area = self.area;
        let [x, y] = self.relief.on_photo(corner);
        mesh.ground_positions.push(local(corner, self.origin));
        mesh.ground_uvs.push([
            ((x - area.min_x) / (area.max_x - area.min_x)) as f32,
            ((area.max_y - y) / (area.max_y - area.min_y)) as f32,
        ]);
        mesh.ground_colors.push([1.0; 3]);
        mesh.ground_positions.len() as u32 - 1
    }

    fn add_walls(&self, mesh: &mut Mesh, index: usize, rings: &[Ring], base: f64) {
        let relief = self.relief;
        let style = &self.styles[index];
        for ring in rings {
            let count = ring.points.len();
            for (corner, &first) in ring.corners.iter().enumerate() {
                let last = ring.corners.get(corner + 1).copied().unwrap_or(count);
                let (start, end) = (ring.points[first], ring.points[last % count]);
                let length = (end[0] - start[0]).hypot(end[1] - start[1]);
                if length < 0.05 {
                    continue;
                }
                let along = [(end[0] - start[0]) / length, (end[1] - start[1]) / length];
                let outward = [along[1], -along[0]];
                let probe = |[x, y]: [f64; 2]| [x + outward[0] * NEIGHBOR_PROBE, y + outward[1] * NEIGHBOR_PROBE];
                let middle = [(start[0] + end[0]) / 2.0, (start[1] + end[1]) / 2.0];
                let [probe_x, probe_y] = probe(middle);
                let neighbor = relief.buildings.at(probe_x, probe_y);
                let party = !neighbor.is_nan() && neighbor != index as f64;
                let eave = (first..=last).map(|point| ring.tops[point % count]).fold(f64::INFINITY, f64::min);
                let color = relief.facade_at(middle[0], middle[1]).map(|channel| channel * sunlight(Some(outward)) * style.tint);
                let shades = || Shades {
                    color,
                    cornice: color.map(|channel| (channel * 1.15).min(255.0)),
                    zinc: [125.0, 132.0, 140.0].map(|channel| channel * sunlight(Some(outward))),
                };
                let layout = Layout {
                    start,
                    along,
                    bay_width: fitted_bay(length, style.bay_width),
                    floor_height: style.floor_height,
                    base,
                    narrow: length < NARROWEST_WINDOWED_WALL,
                };
                let mut pieces = Vec::new();
                for point in first..last {
                    let (a, b) = (ring.points[point % count], ring.points[(point + 1) % count]);
                    let (top_a, top_b) = (ring.tops[point % count], ring.tops[(point + 1) % count]);
                    let bottom = if party {
                        let [x, y] = probe([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]);
                        let beside = relief.surface.at(x, y);
                        if beside.is_nan() { base } else { beside.max(base) }
                    } else {
                        base
                    };
                    if top_a.max(top_b) - bottom < LOWEST_WALL {
                        continue;
                    }
                    let polygon = vec![
                        [a[0], a[1], bottom],
                        [b[0], b[1], bottom],
                        [b[0], b[1], top_b.max(bottom)],
                        [a[0], a[1], top_a.max(bottom)],
                    ];
                    if party {
                        pieces.push(Piece { look: style.look.with_openings(Openings::Blind), polygon, color, bottom: base });
                    } else if style.look.openings == Openings::Windows && eave - base >= STREET_FACADE {
                        pieces.extend(storeys(style, &polygon, base, eave, shades()));
                    } else {
                        pieces.push(Piece { look: style.look, polygon, color, bottom: base });
                    }
                }
                lay(mesh, pieces, &layout, self.origin);
            }
        }
    }
}

struct Roof {
    cells: HashMap<(i64, i64), (f64, Option<usize>)>,
    planes: Vec<[f64; 3]>,
    first: [f64; 2],
    step: f64,
    fallback: f64,
}

impl Roof {
    fn new(relief: &Relief, building: f64, outlines: &[Vec<[f64; 2]>], fallback: f64) -> Self {
        let (surface, owners) = (&relief.surface, &relief.buildings);
        let step = surface.cell_size();
        let (low, high) = bounds(outlines);
        let found: Vec<(f64, f64)> = surface
            .cell_centers_between([low[0] - step, low[1] - step], [high[0] + step, high[1] + step])
            .filter(|&(x, y)| owners.at(x, y) == building && !surface.at(x, y).is_nan())
            .collect();
        let first = found.first().map_or([0.0, 0.0], |&(x, y)| [x, y]);
        let mut roof = Roof { cells: HashMap::new(), planes: Vec::new(), first, step, fallback };
        let planes = relief.roof_planes.get(building as usize).cloned().unwrap_or_default();
        let labels: HashMap<(i64, i64), usize> = planes.labeled.iter().map(|&([x, y], plane)| (roof.place(x, y), plane)).collect();
        roof.cells = found
            .into_iter()
            .map(|(x, y)| {
                let place = roof.place(x, y);
                (place, (surface.at(x, y), labels.get(&place).copied()))
            })
            .collect();
        roof.planes = planes.planes;
        roof
    }

    fn place(&self, x: f64, y: f64) -> (i64, i64) {
        (((x - self.first[0]) / self.step).round() as i64, ((y - self.first[1]) / self.step).round() as i64)
    }

    fn center(&self, (column, row): (i64, i64)) -> [f64; 2] {
        [self.first[0] + column as f64 * self.step, self.first[1] + row as f64 * self.step]
    }

    fn on_plane(&self, plane: usize, x: f64, y: f64) -> f64 {
        let [a, b, c] = self.planes[plane];
        a * x + b * y + c
    }

    fn height(&self, x: f64, y: f64) -> f64 {
        let own = self.place(x, y);
        let cell = self.cells.get(&own).copied().or_else(|| {
            let reach = (ROOF_REACH / self.step).ceil() as i64;
            (-reach..=reach)
                .flat_map(|dc| (-reach..=reach).map(move |dr| (own.0 + dc, own.1 + dr)))
                .filter_map(|around| {
                    let cell = *self.cells.get(&around)?;
                    let [cx, cy] = self.center(around);
                    Some(((cx - x).hypot(cy - y), cell))
                })
                .filter(|&(distance, _)| distance <= ROOF_REACH)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, cell)| cell)
        });
        match cell {
            Some((_, Some(plane))) => self.on_plane(plane, x, y),
            Some((top, None)) => top,
            None => self.fallback,
        }
    }

    fn ridges(&self) -> Vec<[[f64; 2]; 2]> {
        let mut meetings: HashMap<(usize, usize), Vec<[f64; 2]>> = HashMap::new();
        for (&(column, row), &(_, label)) in &self.cells {
            let Some(plane) = label else {
                continue;
            };
            for around in [(column + 1, row), (column, row + 1)] {
                let Some(&(_, Some(other))) = self.cells.get(&around) else {
                    continue;
                };
                if other == plane {
                    continue;
                }
                let ([ax, ay], [bx, by]) = (self.center((column, row)), self.center(around));
                let middle = [(ax + bx) / 2.0, (ay + by) / 2.0];
                if (self.on_plane(plane, middle[0], middle[1]) - self.on_plane(other, middle[0], middle[1])).abs() < RIDGE_MATCH {
                    meetings.entry((plane.min(other), plane.max(other))).or_default().push(middle);
                }
            }
        }
        meetings
            .into_iter()
            .filter(|(_, points)| points.len() >= SHORTEST_RIDGE_CELLS)
            .filter_map(|((one, other), points)| {
                let ([a1, b1, c1], [a2, b2, c2]) = (self.planes[one], self.planes[other]);
                let normal = [a1 - a2, b1 - b2];
                let strength = normal[0].hypot(normal[1]);
                if strength < PARALLEL_PLANES {
                    return None;
                }
                let count = points.len() as f64;
                let centroid = [points.iter().map(|p| p[0]).sum::<f64>() / count, points.iter().map(|p| p[1]).sum::<f64>() / count];
                let level = (normal[0] * centroid[0] + normal[1] * centroid[1] + (c1 - c2)) / (strength * strength);
                let origin = [centroid[0] - normal[0] * level, centroid[1] - normal[1] * level];
                let along = [-normal[1] / strength, normal[0] / strength];
                let shares = points.iter().map(|p| (p[0] - origin[0]) * along[0] + (p[1] - origin[1]) * along[1]);
                let (low, high) = shares.fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), t| (low.min(t), high.max(t)));
                let half = self.step / 2.0;
                Some([
                    [origin[0] + along[0] * (low - half), origin[1] + along[1] * (low - half)],
                    [origin[0] + along[0] * (high + half), origin[1] + along[1] * (high + half)],
                ])
            })
            .collect()
    }
}

fn densified(outline: &[[f64; 2]], roof: &Roof) -> Ring {
    let mut points = Vec::new();
    let mut corners = Vec::new();
    for (position, &start) in outline.iter().enumerate() {
        let end = outline[(position + 1) % outline.len()];
        let pieces = ((end[0] - start[0]).hypot(end[1] - start[1]) / EDGE_STEP).ceil().max(1.0) as usize;
        corners.push(points.len());
        for piece in 0..pieces {
            let share = piece as f64 / pieces as f64;
            points.push([start[0] + (end[0] - start[0]) * share, start[1] + (end[1] - start[1]) * share]);
        }
    }
    let tops = points.iter().map(|&[x, y]| roof.height(x, y)).collect();
    Ring { points, tops, corners }
}

fn kept_inside(ridge: [[f64; 2]; 2], outlines: &[Vec<[f64; 2]>], rings: &[Ring]) -> Option<[[f64; 2]; 2]> {
    let fits = |point: [f64; 2]| inside(outlines, point) && rings.iter().all(|ring| distance_to_line(&ring.points, point, true) >= RIDGE_INSIDE);
    let [mut from, mut to] = ridge;
    let middle = [(from[0] + to[0]) / 2.0, (from[1] + to[1]) / 2.0];
    if !fits(middle) {
        return None;
    }
    for end in [&mut from, &mut to] {
        let (mut good, mut bad) = (middle, *end);
        if fits(bad) {
            continue;
        }
        for _ in 0..12 {
            let half = [(good[0] + bad[0]) / 2.0, (good[1] + bad[1]) / 2.0];
            if fits(half) { good = half } else { bad = half }
        }
        *end = good;
    }
    ((to[0] - from[0]).hypot(to[1] - from[1]) >= 1.0).then_some([from, to])
}

fn clipped(ring: &[[f64; 2]], area: &Area) -> Vec<[f64; 2]> {
    let mut points: Vec<[f64; 2]> = ring.to_vec();
    if points.len() > 1 && points.first() == points.last() {
        points.pop();
    }
    let sides: [(usize, f64, bool); 4] = [(0, area.min_x, true), (0, area.max_x, false), (1, area.min_y, true), (1, area.max_y, false)];
    for (axis, limit, above) in sides {
        if !limit.is_finite() || points.is_empty() {
            continue;
        }
        let keeps = |point: [f64; 2]| if above { point[axis] >= limit } else { point[axis] <= limit };
        let mut kept = Vec::new();
        for (position, &current) in points.iter().enumerate() {
            let next = points[(position + 1) % points.len()];
            if keeps(current) {
                kept.push(current);
            }
            if keeps(current) != keeps(next) {
                let share = (limit - current[axis]) / (next[axis] - current[axis]);
                kept.push([current[0] + (next[0] - current[0]) * share, current[1] + (next[1] - current[1]) * share]);
            }
        }
        points = kept;
    }
    points.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.01);
    points
}

fn signed_area(ring: &[[f64; 2]]) -> f64 {
    ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>() / 2.0
}

fn encircles(ring: &[[f64; 2]], [x, y]: [f64; 2]) -> bool {
    let mut inside = false;
    for (position, &[ax, ay]) in ring.iter().enumerate() {
        let [bx, by] = ring[(position + ring.len() - 1) % ring.len()];
        if (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax) {
            inside = !inside;
        }
    }
    inside
}

fn inside(rings: &[Vec<[f64; 2]>], point: [f64; 2]) -> bool {
    rings.iter().filter(|ring| encircles(ring, point)).count() % 2 == 1
}

fn distance_to_line(line: &[[f64; 2]], point: [f64; 2], closed: bool) -> f64 {
    let segments = if closed { line.len() } else { line.len().saturating_sub(1) };
    (0..segments)
        .map(|position| {
            let (from, to) = (line[position], line[(position + 1) % line.len()]);
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            let share = if length > 0.0 {
                (((point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (from[0] + along[0] * share - point[0]).hypot(from[1] + along[1] * share - point[1])
        })
        .fold(f64::INFINITY, f64::min)
}

fn slope_of([a, b, c]: [[f64; 3]; 3]) -> Option<[f64; 2]> {
    let (ab, ac) = ([b[0] - a[0], b[1] - a[1], b[2] - a[2]], [c[0] - a[0], c[1] - a[1], c[2] - a[2]]);
    let normal = [ab[1] * ac[2] - ab[2] * ac[1], ab[2] * ac[0] - ab[0] * ac[2], ab[0] * ac[1] - ab[1] * ac[0]];
    (normal[2].abs() > 1e-9).then(|| [-normal[0] / normal[2], -normal[1] / normal[2]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_outline_reaching_past_the_scene_is_cut_along_its_edge() {
        let area = Area::around(0.0, 0.0, 10.0);
        let ring = vec![[5.0, -5.0], [15.0, -5.0], [15.0, 5.0], [5.0, 5.0], [5.0, -5.0]];

        let cut = clipped(&ring, &area);

        assert_eq!(cut.len(), 4);
        assert!(cut.iter().all(|&[x, _]| (5.0..=10.0).contains(&x)));
        assert!((signed_area(&cut).abs() - 50.0).abs() < 1e-9);
    }
}
