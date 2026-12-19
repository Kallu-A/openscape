use crate::building::{Building, Material};
use crate::facades::{Look, Openings, Style};
use crate::geometry::noise;
use crate::grid::Grid;
use crate::outlines::Outlines;
use crate::relief::{Lamp, Relief, median};
use crate::roofs::Chimney;
use crate::scene::{Area, photo_color, sunlight};
use crate::trees::{self, Tree};
use image::RgbImage;
use rayon::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::f64::consts::PI;

#[derive(Default)]
pub struct Mesh {
    pub ground_positions: Vec<[f32; 3]>,
    pub ground_uvs: Vec<[f32; 2]>,
    pub ground_colors: Vec<[f32; 3]>,
    pub ground_triangles: Vec<[u32; 3]>,
    pub painted_positions: Vec<[f32; 3]>,
    pub painted_colors: Vec<[f32; 3]>,
    pub painted_triangles: Vec<[u32; 3]>,
    pub facades: Vec<FacadeSurface>,
    pub footprints: Vec<Footprint>,
    pub lamps: Vec<[f32; 3]>,
    pub lamp_heads: Vec<u32>,
    pub crowns: Vec<Crown>,
    pub horizon: Option<Horizon>,
    pub origin: [f64; 3],
    pub provenance: Provenance,
    pub night: bool,
    pub winter: bool,
}

#[derive(Clone, Default)]
pub struct Provenance {
    pub country: String,
    pub coordinates: String,
    pub credit: String,
}

#[derive(Clone)]
pub struct Footprint {
    pub ring: Vec<[f32; 2]>,
    pub base: f32,
    pub top: f32,
    pub nature: String,
    pub usage: String,
    pub floors: Option<f64>,
    pub height: Option<f64>,
}

pub struct Crown {
    pub first: u32,
    pub end: u32,
    pub conifer: bool,
}

pub struct Horizon {
    pub photo: RgbImage,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

const LAMP_REACH: f32 = 9.0;
const LAMP_HEAD_VERTICES: u32 = 24;

impl Mesh {
    pub fn turn_to_night(&mut self) {
        self.night = true;
        let mut nearby: HashMap<(i32, i32), Vec<[f32; 3]>> = HashMap::new();
        for &lamp in &self.lamps {
            let bucket = ((lamp[0] / LAMP_REACH).floor() as i32, (lamp[1] / LAMP_REACH).floor() as i32);
            nearby.entry(bucket).or_default().push(lamp);
        }
        for (color, position) in self.ground_colors.iter_mut().zip(&self.ground_positions) {
            let [red, green, blue] = *color;
            let dusk = [red * 0.62, green * 0.64, blue * 0.74];
            let (column, row) = ((position[0] / LAMP_REACH).floor() as i32, (position[1] / LAMP_REACH).floor() as i32);
            let glow = (-1..=1)
                .flat_map(|i| (-1..=1).map(move |j| (column + i, row + j)))
                .filter_map(|bucket| nearby.get(&bucket))
                .flatten()
                .map(|lamp| {
                    let distance = (lamp[0] - position[0]).hypot(lamp[1] - position[1]);
                    (1.0 - distance / LAMP_REACH).max(0.0).powi(2)
                })
                .fold(0.0_f32, f32::max);
            let warm = [1.0, 0.85, 0.6];
            *color = [0, 1, 2].map(|k| dusk[k] + glow * (warm[k] - dusk[k]).max(0.0));
        }
        for color in &mut self.painted_colors {
            *color = color.map(|channel| channel * 0.55);
        }
        for &first in &self.lamp_heads {
            for color in &mut self.painted_colors[first as usize..(first + LAMP_HEAD_VERTICES) as usize] {
                *color = [1.0, 0.88, 0.62];
            }
        }
        if let Some(horizon) = &mut self.horizon {
            for color in &mut horizon.colors {
                *color = color.map(|channel| channel * 0.45);
            }
        }
    }

    pub fn split(&self, size: f32) -> Vec<([i32; 2], Mesh)> {
        let key = |[east, north, _]: [f32; 3]| [(east / size).floor() as i32, (north / size).floor() as i32];
        let mut tiles: BTreeMap<[i32; 2], Mesh> = BTreeMap::new();
        let blank = || Mesh {
            origin: self.origin,
            provenance: self.provenance.clone(),
            night: self.night,
            winter: self.winter,
            ..Mesh::default()
        };

        for (place, (vertices, triangles)) in share_out(&self.ground_triangles, &self.ground_positions, key) {
            let tile = tiles.entry(place).or_insert_with(blank);
            tile.ground_positions = vertices.iter().map(|&vertex| self.ground_positions[vertex]).collect();
            tile.ground_uvs = vertices.iter().map(|&vertex| self.ground_uvs[vertex]).collect();
            tile.ground_colors = vertices.iter().map(|&vertex| self.ground_colors[vertex]).collect();
            tile.ground_triangles = triangles;
        }
        for (place, (vertices, triangles)) in share_out(&self.painted_triangles, &self.painted_positions, key) {
            let tile = tiles.entry(place).or_insert_with(blank);
            tile.painted_positions = vertices.iter().map(|&vertex| self.painted_positions[vertex]).collect();
            tile.painted_colors = vertices.iter().map(|&vertex| self.painted_colors[vertex]).collect();
            tile.painted_triangles = triangles;
        }
        for facade in &self.facades {
            for (place, (vertices, triangles)) in share_out(&facade.triangles, &facade.positions, key) {
                tiles.entry(place).or_insert_with(blank).facades.push(FacadeSurface {
                    look: facade.look,
                    positions: vertices.iter().map(|&vertex| facade.positions[vertex]).collect(),
                    uvs: vertices.iter().map(|&vertex| facade.uvs[vertex]).collect(),
                    colors: vertices.iter().map(|&vertex| facade.colors[vertex]).collect(),
                    triangles,
                });
            }
        }
        for footprint in &self.footprints {
            let count = footprint.ring.len().max(1) as f32;
            let east = footprint.ring.iter().map(|point| point[0]).sum::<f32>() / count;
            let north = footprint.ring.iter().map(|point| point[1]).sum::<f32>() / count;
            if let Some(tile) = tiles.get_mut(&key([east, north, 0.0])) {
                tile.footprints.push(footprint.clone());
            }
        }
        tiles.into_iter().collect()
    }

    pub fn turn_to_winter(&mut self) {
        self.winter = true;
        let snow = [0.93, 0.95, 0.98];
        for crown in &self.crowns {
            let range = crown.first as usize..crown.end as usize;
            let heights = self.painted_positions[range.clone()].iter().map(|position| position[2]);
            let low = heights.clone().fold(f32::INFINITY, f32::min);
            let high = heights.fold(f32::NEG_INFINITY, f32::max);
            for index in range {
                let share = (self.painted_positions[index][2] - low) / (high - low).max(0.01);
                let bare = if crown.conifer {
                    self.painted_colors[index].map(|channel| channel * 0.85)
                } else {
                    [0.42, 0.38, 0.35].map(|channel| channel * (0.6 + 0.4 * share))
                };
                let snowed = ((share - 0.5) / 0.5).clamp(0.0, 1.0) * if crown.conifer { 0.7 } else { 0.85 };
                self.painted_colors[index] = [0, 1, 2].map(|k| bare[k] + snowed * (snow[k] - bare[k]));
            }
        }
    }
}

fn share_out(
    triangles: &[[u32; 3]],
    positions: &[[f32; 3]],
    key: impl Fn([f32; 3]) -> [i32; 2],
) -> BTreeMap<[i32; 2], (Vec<usize>, Vec<[u32; 3]>)> {
    let mut shares: BTreeMap<[i32; 2], (Vec<usize>, Vec<[u32; 3]>, HashMap<u32, u32>)> = BTreeMap::new();
    for triangle in triangles {
        let corners = triangle.map(|vertex| positions[vertex as usize]);
        let center = [0, 1, 2].map(|k| corners.iter().map(|corner| corner[k]).sum::<f32>() / 3.0);
        let (vertices, renumbered_triangles, renumbered) = shares.entry(key(center)).or_default();
        let renumbered_triangle = triangle.map(|vertex| {
            *renumbered.entry(vertex).or_insert_with(|| {
                vertices.push(vertex as usize);
                vertices.len() as u32 - 1
            })
        });
        renumbered_triangles.push(renumbered_triangle);
    }
    shares.into_iter().map(|(place, (vertices, triangles, _))| (place, (vertices, triangles))).collect()
}

pub fn horizon(wide: &Area, terrain: &Grid, photo: RgbImage, scene: &Area, origin: [f64; 3]) -> Horizon {
    let cell = terrain.cell_size();
    let (columns, rows) = (terrain.columns(), terrain.rows());
    let centers: Vec<(f64, f64)> = terrain.cell_centers().collect();
    let positions: Vec<[f32; 3]> = centers.iter().map(|&(x, y)| local([x, y, terrain.at(x, y) - 0.5], origin)).collect();
    let uvs = centers
        .iter()
        .map(|&(x, y)| {
            [
                ((x - wide.min_x) / (wide.max_x - wide.min_x)) as f32,
                ((wide.max_y - y) / (wide.max_y - wide.min_y)) as f32,
            ]
        })
        .collect();
    let mut triangles = Vec::new();
    for row in 0..rows - 1 {
        for column in 0..columns - 1 {
            let (x, y) = centers[row * columns + column];
            let (middle_x, middle_y) = (x + cell / 2.0, y + cell / 2.0);
            let in_scene = middle_x > scene.min_x && middle_x < scene.max_x && middle_y > scene.min_y && middle_y < scene.max_y;
            if in_scene {
                continue;
            }
            let [a, b, c, d] = [
                row * columns + column,
                row * columns + column + 1,
                (row + 1) * columns + column + 1,
                (row + 1) * columns + column,
            ]
            .map(|index| index as u32);
            triangles.push([a, b, c]);
            triangles.push([a, c, d]);
        }
    }
    Horizon { photo, colors: vec![[1.0; 3]; positions.len()], positions, uvs, triangles }
}

pub struct FacadeSurface {
    pub look: Look,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

pub fn build(relief: &Relief, photo: &RgbImage, buildings: &[Building], area: &Area) -> Mesh {
    let surface = &relief.surface;
    let columns = surface.columns();
    let origin = [(area.min_x + area.max_x) / 2.0, (area.min_y + area.max_y) / 2.0, relief.lowest];
    let corners: Vec<[f64; 3]> = surface.cell_centers().map(|(x, y)| [x, y, surface.at(x, y)]).collect();

    let outlines = Outlines::new(buildings);
    let styles: Vec<Style> = buildings.iter().map(|building| Style::of(Some(building))).collect();
    let bases: Vec<f64> = buildings
        .iter()
        .map(|building| {
            building
                .rings
                .iter()
                .flatten()
                .map(|&[x, y]| relief.ground.at(x, y))
                .filter(|height| !height.is_nan())
                .fold(f64::INFINITY, f64::min)
        })
        .collect();
    let placed: Vec<[f64; 3]> = corners
        .iter()
        .map(|&[x, y, z]| {
            let [x, y] = outlines.snap([x, y]);
            [x, y, z]
        })
        .collect();

    let ground_positions = placed.iter().map(|&corner| local(corner, origin)).collect();
    let ground_uvs = placed
        .iter()
        .map(|&corner| {
            let [x, y] = relief.on_photo(corner);
            [
                ((x - area.min_x) / (area.max_x - area.min_x)) as f32,
                ((area.max_y - y) / (area.max_y - area.min_y)) as f32,
            ]
        })
        .collect();

    let ground_colors = corners
        .par_iter()
        .map(|&[x, y, z]| {
            let light = openness(surface, x, y, z);
            let tint = if relief.water.at(x, y).is_nan() { [1.0, 1.0, 1.0] } else { [0.9, 0.96, 1.0] };
            tint.map(|channel| (channel * light) as f32)
        })
        .collect();

    let mut tops = vec![f64::NEG_INFINITY; buildings.len()];
    for (x, y) in relief.buildings.cell_centers() {
        let building = relief.buildings.at(x, y);
        if !building.is_nan() {
            tops[building as usize] = tops[building as usize].max(surface.at(x, y));
        }
    }

    let mut mesh = Mesh {
        ground_positions,
        ground_uvs,
        ground_colors,
        footprints: buildings
            .iter()
            .enumerate()
            .map(|(index, building)| {
                let base = if bases[index].is_finite() { bases[index] } else { relief.lowest };
                let top = if tops[index].is_finite() { tops[index] } else { base + building.height.unwrap_or(6.0) };
                Footprint {
                    ring: building.rings.first().map_or_else(Vec::new, |ring| {
                        ring.iter().map(|&[x, y]| [(x - origin[0]) as f32, (y - origin[1]) as f32]).collect()
                    }),
                    base: (base - origin[2]) as f32,
                    top: (top - origin[2]) as f32,
                    nature: building.nature.clone(),
                    usage: building.usage.clone(),
                    floors: building.floors,
                    height: building.height,
                }
            })
            .collect(),
        lamps: relief.lamps.iter().map(|lamp| local([lamp.x, lamp.y, lamp.ground], origin)).collect(),
        origin,
        ..Mesh::default()
    };
    let mut ground_cells = vec![false; (columns - 1) * (surface.rows() - 1)];
    for row in 0..surface.rows() - 1 {
        for column in 0..columns - 1 {
            let quad = [
                row * columns + column,
                row * columns + column + 1,
                (row + 1) * columns + column + 1,
                (row + 1) * columns + column,
            ];
            let heights = quad.map(|index| corners[index][2]);
            let highest = (0..4).max_by(|&a, &b| heights[a].total_cmp(&heights[b])).unwrap_or(0);
            let rise = heights[highest] - heights.iter().copied().fold(f64::INFINITY, f64::min);

            let wall = (rise > 1.5).then(|| {
                let [x, y, _] = corners[quad[highest]];
                let middle = [0, 1, 2].map(|axis| quad.iter().map(|&index| corners[index][axis]).sum::<f64>() / 4.0);
                let east = surface.at(middle[0] + 1.5, middle[1]) - surface.at(middle[0] - 1.5, middle[1]);
                let north = surface.at(middle[0], middle[1] + 1.5) - surface.at(middle[0], middle[1] - 1.5);
                let length = east.hypot(north);
                let facing = (length > 0.5).then(|| [-east / length, -north / length]);
                ([x, y], middle, facing)
            });

            if let Some(([x, y], middle, facing)) = wall {
                let building = relief.building_at(x, y);
                let default_style = Style::of(None);
                let style = building.map_or(&default_style, |index| &styles[index]);
                let base = building
                    .map(|index| bases[index])
                    .filter(|base| base.is_finite())
                    .unwrap_or_else(|| relief.ground.at(middle[0], middle[1]));
                let (start, along, facing) = match outlines.edge_near([middle[0], middle[1]]) {
                    Some([a, b]) if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.0 => {
                        let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                        let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
                        let away_from_roof = (middle[0] - x) * along[1] - (middle[1] - y) * along[0];
                        let side = if away_from_roof < 0.0 { -1.0 } else { 1.0 };
                        (a, along, Some([side * along[1], -side * along[0]]))
                    }
                    _ => ([0.0, 0.0], facing.map_or([1.0, 0.0], |[east, north]| [-north, east]), facing),
                };
                let color = relief.facade_at(x, y).map(|channel| channel * sunlight(facing) * style.tint);
                let zinc = [125.0, 132.0, 140.0].map(|channel| channel * sunlight(facing));
                let cornice = color.map(|channel| (channel * 1.15).min(255.0));

                let quad_corners = quad.map(|index| placed[index]);
                let foot = quad_corners.iter().map(|corner| corner[2]).fold(f64::INFINITY, f64::min);
                let top = heights[highest];
                let street_facade = foot - relief.ground.at(middle[0], middle[1]) < 2.0 && top - foot >= 4.0;
                let on_outline = outlines.distance([middle[0], middle[1]]).is_some_and(|distance| distance < 0.6);
                let flats = style.look.openings == Openings::Windows;

                let mut pieces: Vec<(Look, Vec<[f64; 3]>, [f64; 3], f64)> = Vec::new();
                if street_facade && flats {
                    let ground_floor = base + style.floor_height;
                    let street = if style.shops { Openings::Shopfront } else { Openings::Entrance };
                    let (below, above) = split_at_height(&quad_corners, ground_floor);
                    pieces.push((style.look.with_openings(street), below, color, base));
                    let roof_line = if style.mansard { top - style.floor_height } else { top };
                    if roof_line - 0.5 > ground_floor {
                        let (floors, rest) = split_at_height(&above, roof_line - 0.5);
                        let (band, roof) = split_at_height(&rest, roof_line);
                        pieces.push((style.look, floors, color, base));
                        pieces.push((Look::plain(Openings::Blind, Material::Render), band, cornice, base));
                        pieces.push((Look::plain(Openings::Mansard, Material::Render), roof, zinc, roof_line));
                    } else {
                        pieces.push((style.look, above, color, base));
                    }
                } else if street_facade {
                    pieces.push((style.look, quad_corners.to_vec(), color, base));
                } else if on_outline || building.is_none() {
                    pieces.push((style.look.with_openings(Openings::Blind), quad_corners.to_vec(), color, base));
                } else {
                    pieces.push((Look::plain(Openings::Zinc, Material::Render), quad_corners.to_vec(), zinc, base));
                }

                for (look, polygon, color, bottom) in pieces {
                    let span = polygon.iter().map(|corner| corner[2]).fold(f64::NEG_INFINITY, f64::max)
                        - polygon.iter().map(|corner| corner[2]).fold(f64::INFINITY, f64::min);
                    if polygon.len() < 3 || span < 0.01 {
                        continue;
                    }
                    let (bays, floors) = look.openings.tile();
                    let facade = facade_surface(&mut mesh.facades, look);
                    let first = facade.positions.len() as u32;
                    for &[px, py, pz] in &polygon {
                        let occlusion = 0.7 + 0.3 * ((pz - base) / 8.0).clamp(0.0, 1.0);
                        let across = (px - start[0]) * along[0] + (py - start[1]) * along[1];
                        facade.positions.push(local([px, py, pz], origin));
                        facade.uvs.push([
                            (across / (style.bay_width * bays as f64)) as f32,
                            (-(pz - bottom) / (style.floor_height * floors as f64)) as f32,
                        ]);
                        facade.colors.push(color.map(|channel| (channel * occlusion / 255.0).clamp(0.0, 1.0) as f32));
                    }
                    for corner in 1..polygon.len() as u32 - 1 {
                        facade.triangles.push([first, first + corner, first + corner + 1]);
                    }
                }
            } else {
                ground_cells[row * (columns - 1) + column] = true;
            }
        }
    }

    let step = surface.cell_size();
    let [first_x, first_y, _] = corners[0];
    let mut near_lamp = vec![false; ground_cells.len()];
    let reach = ((LAMP_REACH as f64 + 1.0) / step).ceil() as i64;
    for lamp in &relief.lamps {
        let column = ((lamp.x - first_x) / step).floor() as i64;
        let row = ((lamp.y - first_y) / step).floor() as i64;
        for c in column - reach..=column + reach {
            for r in row - reach..=row + reach {
                if c >= 0 && r >= 0 && (c as usize) < columns - 1 && (r as usize) < surface.rows() - 1 {
                    near_lamp[r as usize * (columns - 1) + c as usize] = true;
                }
            }
        }
    }

    add_plinth(&mut mesh, columns, surface.rows());
    merge_flat_ground(&mut mesh, columns, surface.rows(), &ground_cells, &near_lamp);
    drop_unused_ground_vertices(&mut mesh);

    for chimney in &relief.chimneys {
        add_chimney(&mut mesh, chimney, origin);
    }
    for lamp in &relief.lamps {
        add_lamp(&mut mesh, lamp, origin);
    }

    for tree in trees::find(relief) {
        let [photo_x, photo_y] = relief.on_photo([tree.x, tree.y, tree.ground + tree.height]);
        let reach = tree.crown_radius / 2.0;
        let samples: Vec<[u8; 3]> = (-4..=4)
            .flat_map(|i| (-4..=4).map(move |j| (i as f64 * reach / 4.0, j as f64 * reach / 4.0)))
            .map(|(dx, dy)| photo_color(photo, area, photo_x + dx, photo_y + dy))
            .collect();
        add_tree(&mut mesh, &tree, leafy(median(&samples)), origin);
    }
    mesh
}

fn facade_surface(facades: &mut Vec<FacadeSurface>, look: Look) -> &mut FacadeSurface {
    let index = match facades.iter().position(|facade| facade.look == look) {
        Some(index) => index,
        None => {
            facades.push(FacadeSurface {
                look,
                positions: Vec::new(),
                uvs: Vec::new(),
                colors: Vec::new(),
                triangles: Vec::new(),
            });
            facades.len() - 1
        }
    };
    &mut facades[index]
}

fn local([x, y, z]: [f64; 3], origin: [f64; 3]) -> [f32; 3] {
    [(x - origin[0]) as f32, (y - origin[1]) as f32, (z - origin[2]) as f32]
}

fn paint(mesh: &mut Mesh, position: [f32; 3], color: [f64; 3]) {
    mesh.painted_positions.push(position);
    mesh.painted_colors.push(color.map(|channel| (channel / 255.0).clamp(0.0, 1.0) as f32));
}

fn merge_flat_ground(mesh: &mut Mesh, columns: usize, rows: usize, ground_cells: &[bool], keep_fine: &[bool]) {
    let (cell_columns, cell_rows) = (columns - 1, rows - 1);
    let vertex = |column: usize, row: usize| row * columns + column;
    let tolerance = [1e-3, 1e-3, 1e-3, 1e-5, 1e-5, 2e-3, 2e-3, 2e-3];
    let attributes = |mesh: &Mesh, index: usize| -> [f64; 8] {
        let [x, y, z] = mesh.ground_positions[index];
        let [u, v] = mesh.ground_uvs[index];
        let [red, green, blue] = mesh.ground_colors[index];
        [x, y, z, u, v, red, green, blue].map(f64::from)
    };

    let view: &Mesh = mesh;
    let mut taken = vec![false; cell_columns * cell_rows];
    let mut patches = Vec::new();
    for row in 0..cell_rows {
        for column in 0..cell_columns {
            if taken[row * cell_columns + column] || !ground_cells[row * cell_columns + column] {
                continue;
            }
            let start = attributes(view, vertex(column, row));
            let next_column = attributes(view, vertex(column + 1, row));
            let next_row = attributes(view, vertex(column, row + 1));
            let fits = |c: usize, r: usize| {
                let actual = attributes(view, vertex(c, r));
                (0..8).all(|k| {
                    let expected = start[k]
                        + (c as f64 - column as f64) * (next_column[k] - start[k])
                        + (r as f64 - row as f64) * (next_row[k] - start[k]);
                    (actual[k] - expected).abs() <= tolerance[k]
                })
            };
            let flat = |c: usize, r: usize| {
                ground_cells[r * cell_columns + c]
                    && !keep_fine[r * cell_columns + c]
                    && !taken[r * cell_columns + c]
                    && fits(c, r)
                    && fits(c + 1, r)
                    && fits(c, r + 1)
                    && fits(c + 1, r + 1)
            };
            let (mut end_column, mut end_row) = (column + 1, row + 1);
            if flat(column, row) {
                while end_column < cell_columns && end_column - column < 48 && flat(end_column, row) {
                    end_column += 1;
                }
                while end_row < cell_rows && end_row - row < 48 && (column..end_column).all(|c| flat(c, end_row)) {
                    end_row += 1;
                }
            }
            for r in row..end_row {
                for c in column..end_column {
                    taken[r * cell_columns + c] = true;
                }
            }
            patches.push((column, row, end_column, end_row));
        }
    }

    for (column, row, end_column, end_row) in patches {
        if (end_column - column) * (end_row - row) == 1 {
            let [a, b, c, d] =
                [vertex(column, row), vertex(column + 1, row), vertex(column + 1, row + 1), vertex(column, row + 1)]
                    .map(|index| index as u32);
            mesh.ground_triangles.push([a, b, c]);
            mesh.ground_triangles.push([a, c, d]);
            continue;
        }
        let corners = [
            vertex(column, row),
            vertex(end_column, row),
            vertex(end_column, end_row),
            vertex(column, end_row),
        ];
        let center = mesh.ground_positions.len() as u32;
        let average = |values: [[f32; 3]; 4]| [0, 1, 2].map(|k| values.iter().map(|value| value[k]).sum::<f32>() / 4.0);
        mesh.ground_positions.push(average(corners.map(|index| mesh.ground_positions[index])));
        mesh.ground_colors.push(average(corners.map(|index| mesh.ground_colors[index])));
        let uvs = corners.map(|index| mesh.ground_uvs[index]);
        mesh.ground_uvs.push([0, 1].map(|k| uvs.iter().map(|uv| uv[k]).sum::<f32>() / 4.0));

        let ring: Vec<u32> = (column..end_column)
            .map(|c| vertex(c, row))
            .chain((row..end_row).map(|r| vertex(end_column, r)))
            .chain((column + 1..=end_column).rev().map(|c| vertex(c, end_row)))
            .chain((row + 1..=end_row).rev().map(|r| vertex(column, r)))
            .map(|index| index as u32)
            .collect();
        for (index, &from) in ring.iter().enumerate() {
            mesh.ground_triangles.push([center, from, ring[(index + 1) % ring.len()]]);
        }
    }
}

fn drop_unused_ground_vertices(mesh: &mut Mesh) {
    let mut renumbered = vec![u32::MAX; mesh.ground_positions.len()];
    let (mut positions, mut uvs, mut colors) = (Vec::new(), Vec::new(), Vec::new());
    for index in mesh.ground_triangles.iter_mut().flatten() {
        let old = *index as usize;
        if renumbered[old] == u32::MAX {
            renumbered[old] = positions.len() as u32;
            positions.push(mesh.ground_positions[old]);
            uvs.push(mesh.ground_uvs[old]);
            colors.push(mesh.ground_colors[old]);
        }
        *index = renumbered[old];
    }
    mesh.ground_positions = positions;
    mesh.ground_uvs = uvs;
    mesh.ground_colors = colors;
}

fn openness(surface: &Grid, x: f64, y: f64, z: f64) -> f64 {
    let blocked: f64 = (0..8)
        .map(|direction| {
            let angle = direction as f64 * PI / 4.0;
            let steepest = [1.0, 2.0, 4.0, 8.0]
                .iter()
                .map(|&distance| (surface.at(x + angle.cos() * distance, y + angle.sin() * distance) - z) / distance)
                .filter(|slope| !slope.is_nan())
                .fold(0.0, f64::max);
            steepest.atan() / (PI / 2.0)
        })
        .sum();
    (1.0 - 0.6 * blocked / 8.0).clamp(0.5, 1.0)
}

fn split_at_height(polygon: &[[f64; 3]], level: f64) -> (Vec<[f64; 3]>, Vec<[f64; 3]>) {
    let mut below = Vec::new();
    let mut above = Vec::new();
    for (index, &current) in polygon.iter().enumerate() {
        let next = polygon[(index + 1) % polygon.len()];
        if current[2] < level {
            below.push(current);
        } else {
            above.push(current);
        }
        if (current[2] < level) != (next[2] < level) {
            let t = (level - current[2]) / (next[2] - current[2]);
            let crossing = [0, 1, 2].map(|axis| current[axis] + t * (next[axis] - current[axis]));
            below.push(crossing);
            above.push(crossing);
        }
    }
    (below, above)
}

fn add_plinth(mesh: &mut Mesh, columns: usize, rows: usize) {
    let base = -3.0;
    let border: Vec<usize> = (0..columns)
        .chain((1..rows).map(|row| row * columns + columns - 1))
        .chain((0..columns - 1).rev().map(|column| (rows - 1) * columns + column))
        .chain((1..rows - 1).rev().map(|row| row * columns))
        .collect();

    let first = mesh.painted_positions.len() as u32;
    for &index in &border {
        let [x, y, z] = mesh.ground_positions[index];
        paint(mesh, [x, y, z], [95.0, 88.0, 78.0]);
        paint(mesh, [x, y, base], [45.0, 42.0, 38.0]);
    }
    let count = border.len() as u32;
    for side in 0..count {
        let next = (side + 1) % count;
        let (top, bottom) = (first + 2 * side, first + 2 * side + 1);
        let (next_top, next_bottom) = (first + 2 * next, first + 2 * next + 1);
        mesh.painted_triangles.push([top, bottom, next_bottom]);
        mesh.painted_triangles.push([top, next_bottom, next_top]);
    }
    let corners = [0, columns - 1, columns + rows - 2, 2 * columns + rows - 3].map(|corner| first + 2 * corner as u32 + 1);
    mesh.painted_triangles.push([corners[0], corners[2], corners[1]]);
    mesh.painted_triangles.push([corners[0], corners[3], corners[2]]);
}

fn add_lamp(mesh: &mut Mesh, lamp: &Lamp, origin: [f64; 3]) {
    let pole = 0.08;
    let first = mesh.painted_positions.len() as u32;
    for z in [lamp.ground, lamp.top - 0.2] {
        for side in 0..6 {
            let azimuth = side as f64 * PI / 3.0;
            let outward = [azimuth.cos(), azimuth.sin()];
            let position = [lamp.x + pole * outward[0], lamp.y + pole * outward[1], z];
            paint(mesh, local(position, origin), [60.0, 62.0, 66.0].map(|channel| channel * sunlight(Some(outward))));
        }
    }
    for side in 0..6 {
        let next = (side + 1) % 6;
        mesh.painted_triangles.push([first + side, first + next, first + 6 + next]);
        mesh.painted_triangles.push([first + side, first + 6 + next, first + 6 + side]);
    }
    mesh.lamp_heads.push(mesh.painted_positions.len() as u32);
    add_box(mesh, [lamp.x - 0.22, lamp.y - 0.22, lamp.top - 0.25], [lamp.x + 0.22, lamp.y + 0.22, lamp.top], [205.0, 205.0, 195.0], origin);
}

fn add_box(mesh: &mut Mesh, low: [f64; 3], high: [f64; 3], color: [f64; 3], origin: [f64; 3]) {
    let [west, south, bottom] = low;
    let [east, north, top] = high;
    let faces = [
        ([[west, south, bottom], [east, south, bottom], [east, south, top], [west, south, top]], Some([0.0, -1.0])),
        ([[east, south, bottom], [east, north, bottom], [east, north, top], [east, south, top]], Some([1.0, 0.0])),
        ([[east, north, bottom], [west, north, bottom], [west, north, top], [east, north, top]], Some([0.0, 1.0])),
        ([[west, north, bottom], [west, south, bottom], [west, south, top], [west, north, top]], Some([-1.0, 0.0])),
        ([[west, south, top], [east, south, top], [east, north, top], [west, north, top]], None),
        ([[west, south, bottom], [west, north, bottom], [east, north, bottom], [east, south, bottom]], None),
    ];
    for (corners, outward) in faces {
        let first = mesh.painted_positions.len() as u32;
        for corner in corners {
            paint(mesh, local(corner, origin), color.map(|channel| channel * sunlight(outward)));
        }
        mesh.painted_triangles.push([first, first + 1, first + 2]);
        mesh.painted_triangles.push([first, first + 2, first + 3]);
    }
}

fn add_chimney(mesh: &mut Mesh, chimney: &Chimney, origin: [f64; 3]) {
    let [west, south] = chimney.low;
    let [east, north] = chimney.high;
    let (bottom, top) = (chimney.base - 0.3, chimney.top);
    let brick = [150.0, 88.0, 70.0];
    let sides = [
        ([[west, south], [east, south]], [0.0, -1.0]),
        ([[east, south], [east, north]], [1.0, 0.0]),
        ([[east, north], [west, north]], [0.0, 1.0]),
        ([[west, north], [west, south]], [-1.0, 0.0]),
    ];
    for ([a, b], outward) in sides {
        let first = mesh.painted_positions.len() as u32;
        let color = brick.map(|channel| channel * sunlight(Some(outward)));
        for [x, y, z] in [[a[0], a[1], bottom], [b[0], b[1], bottom], [b[0], b[1], top], [a[0], a[1], top]] {
            paint(mesh, local([x, y, z], origin), color);
        }
        mesh.painted_triangles.push([first, first + 1, first + 2]);
        mesh.painted_triangles.push([first, first + 2, first + 3]);
    }
    let first = mesh.painted_positions.len() as u32;
    for [x, y] in [[west, south], [east, south], [east, north], [west, north]] {
        paint(mesh, local([x, y, top], origin), [80.0, 68.0, 62.0]);
    }
    mesh.painted_triangles.push([first, first + 1, first + 2]);
    mesh.painted_triangles.push([first, first + 2, first + 3]);
}

fn leafy(photo_color: [f64; 3]) -> [f64; 3] {
    let foliage = [70.0, 100.0, 55.0];
    let brightness = photo_color.iter().sum::<f64>() / foliage.iter().sum::<f64>();
    [0, 1, 2].map(|channel| 0.4 * photo_color[channel] + 0.6 * foliage[channel] * brightness)
}

fn add_tree(mesh: &mut Mesh, tree: &Tree, crown_color: [f64; 3], origin: [f64; 3]) {
    let radius = tree.crown_radius;
    let depth = tree.height * 0.35;
    let crown_center = [tree.x, tree.y, tree.ground + tree.height - depth];
    let crown_bottom = tree.ground + tree.height - 2.0 * depth;

    if tree.conifer {
        let radius = (tree.height * 0.22).clamp(1.2, 4.0).min(radius);
        let color = crown_color.map(|channel| channel * 0.8);
        let apex = [tree.x, tree.y, tree.ground + tree.height];
        let skirt = tree.ground + 0.2 * tree.height;
        let segments = 10;
        let first = mesh.painted_positions.len() as u32;
        paint(mesh, local(apex, origin), color);
        for segment in 0..segments {
            let azimuth = segment as f64 * 2.0 * PI / segments as f64;
            let outward = [azimuth.cos(), azimuth.sin()];
            let position = [tree.x + radius * outward[0], tree.y + radius * outward[1], skirt];
            paint(mesh, local(position, origin), color.map(|channel| channel * 0.55 * sunlight(Some(outward))));
        }
        paint(mesh, local([tree.x, tree.y, skirt], origin), color.map(|channel| channel * 0.35));
        for segment in 0..segments {
            let next = (segment + 1) % segments;
            mesh.painted_triangles.push([first, first + 1 + segment, first + 1 + next]);
            mesh.painted_triangles.push([first + 1 + segments, first + 1 + next, first + 1 + segment]);
        }
        let end = mesh.painted_positions.len() as u32;
        mesh.crowns.push(Crown { first, end, conifer: true });
        add_trunk(mesh, tree, skirt, origin);
        return;
    }
    let first = mesh.painted_positions.len() as u32;

    let chance = noise(tree.x, tree.y, 0.0);
    let side_lobes = if radius < 2.0 || chance < 0.4 {
        0
    } else if chance < 0.75 {
        1
    } else {
        2
    };
    if side_lobes == 0 {
        add_crown_lobe(mesh, crown_center, radius, depth, crown_color, origin);
    } else {
        add_crown_lobe(mesh, crown_center, 0.8 * radius, depth, crown_color, origin);
        for lobe in 0..side_lobes {
            let azimuth = chance * 2.0 * PI + lobe as f64 * 2.0 * PI / 3.0;
            let center = [
                crown_center[0] + 0.4 * radius * azimuth.cos(),
                crown_center[1] + 0.4 * radius * azimuth.sin(),
                crown_center[2] - 0.2 * depth,
            ];
            let shade = 0.9 + 0.1 * lobe as f64;
            add_crown_lobe(mesh, center, 0.6 * radius, 0.75 * depth, crown_color.map(|channel| channel * shade), origin);
        }
    }
    let end = mesh.painted_positions.len() as u32;
    mesh.crowns.push(Crown { first, end, conifer: false });

    add_trunk(mesh, tree, crown_bottom, origin);
}

fn add_trunk(mesh: &mut Mesh, tree: &Tree, crown_bottom: f64, origin: [f64; 3]) {
    let trunk_radius = 0.15 + 0.01 * tree.height;
    let first = mesh.painted_positions.len() as u32;
    for z in [tree.ground, crown_bottom] {
        for side in 0..6 {
            let azimuth = side as f64 * PI / 3.0;
            let outward = [azimuth.cos(), azimuth.sin()];
            let position = [tree.x + trunk_radius * outward[0], tree.y + trunk_radius * outward[1], z];
            paint(mesh, local(position, origin), [95.0, 75.0, 55.0].map(|channel| channel * sunlight(Some(outward))));
        }
    }
    for side in 0..6 {
        let next = (side + 1) % 6;
        mesh.painted_triangles.push([first + side, first + next, first + 6 + next]);
        mesh.painted_triangles.push([first + side, first + 6 + next, first + 6 + side]);
    }
}

fn add_crown_lobe(mesh: &mut Mesh, center: [f64; 3], radius: f64, depth: f64, color: [f64; 3], origin: [f64; 3]) {
    let segments = 8;
    let rings = 4;

    let first = mesh.painted_positions.len() as u32;
    let crown_vertex = |mesh: &mut Mesh, normal: [f64; 3]| {
        let position = [
            center[0] + radius * normal[0],
            center[1] + radius * normal[1],
            center[2] + depth * normal[2],
        ];
        let light = 0.35 + 0.65 * ((normal[2] + 1.0) / 2.0).powf(0.7) + 0.1 * (-(normal[0] + normal[1]) * 0.71).max(0.0);
        paint(mesh, local(position, origin), color.map(|channel| channel * light));
    };
    crown_vertex(mesh, [0.0, 0.0, 1.0]);
    for ring in 1..=rings {
        let polar = ring as f64 * PI / (rings + 1) as f64;
        for segment in 0..segments {
            let azimuth = segment as f64 * 2.0 * PI / segments as f64;
            crown_vertex(
                mesh,
                [polar.sin() * azimuth.cos(), polar.sin() * azimuth.sin(), polar.cos()],
            );
        }
    }
    crown_vertex(mesh, [0.0, 0.0, -1.0]);

    let ring_start = |ring: u32| first + 1 + (ring - 1) * segments;
    let bottom = first + 1 + rings * segments;
    for segment in 0..segments {
        let next = (segment + 1) % segments;
        mesh.painted_triangles.push([first, ring_start(1) + segment, ring_start(1) + next]);
        for ring in 1..rings {
            let (upper, lower) = (ring_start(ring), ring_start(ring + 1));
            mesh.painted_triangles.push([upper + segment, lower + segment, lower + next]);
            mesh.painted_triangles.push([upper + segment, lower + next, upper + next]);
        }
        mesh.painted_triangles.push([bottom, ring_start(rings) + next, ring_start(rings) + segment]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::Kind;
    use crate::scene::LidarPoint;
    use image::Rgb;

    fn walls(mesh: &Mesh) -> Vec<[f32; 3]> {
        mesh.facades.iter().flat_map(|facade| facade.positions.iter().copied()).collect()
    }

    #[test]
    fn a_scene_cut_into_tiles_keeps_every_triangle_once_and_each_building_in_its_own_tile() {
        let mesh = Mesh {
            ground_positions: vec![[10.0, 10.0, 0.0], [20.0, 10.0, 0.0], [10.0, 20.0, 0.0], [310.0, 10.0, 0.0], [320.0, 10.0, 0.0], [310.0, 20.0, 0.0]],
            ground_uvs: vec![[0.0, 0.0]; 6],
            ground_colors: vec![[1.0; 3]; 6],
            ground_triangles: vec![[0, 1, 2], [3, 4, 5]],
            footprints: vec![Footprint {
                ring: vec![[300.0, 0.0], [330.0, 0.0], [330.0, 30.0], [300.0, 30.0]],
                base: 0.0,
                top: 10.0,
                nature: String::new(),
                usage: String::new(),
                floors: None,
                height: None,
            }],
            night: true,
            ..Mesh::default()
        };

        let tiles = mesh.split(200.0);

        assert_eq!(tiles.len(), 2);
        assert!(tiles.iter().all(|(_, tile)| tile.ground_triangles.len() == 1 && tile.ground_positions.len() == 3 && tile.night));
        assert_eq!(tiles.iter().map(|(_, tile)| tile.footprints.len()).collect::<Vec<_>>(), vec![0, 1]);
    }

    #[test]
    fn at_night_the_street_under_a_lamp_post_is_lit_and_further_away_it_stays_dark() {
        let mut mesh = Mesh {
            ground_positions: vec![[1.0, 0.0, 0.0], [30.0, 0.0, 0.0]],
            ground_colors: vec![[1.0; 3]; 2],
            lamps: vec![[0.0, 0.0, 0.0]],
            ..Mesh::default()
        };

        mesh.turn_to_night();

        assert!(mesh.ground_colors[0][0] > 0.85);
        assert!(mesh.ground_colors[1][0] < 0.65);
    }

    #[test]
    fn in_winter_tree_tops_turn_white_and_their_lower_crown_stays_darker() {
        let mut mesh = Mesh {
            painted_positions: vec![[0.0, 0.0, 4.0], [0.0, 0.0, 8.0], [0.0, 0.0, 12.0]],
            painted_colors: vec![[0.3, 0.5, 0.25]; 3],
            crowns: vec![Crown { first: 0, end: 3, conifer: false }],
            ..Mesh::default()
        };

        mesh.turn_to_winter();

        assert!(mesh.painted_colors[2].iter().all(|&channel| channel > 0.8));
        assert!(mesh.painted_colors[0][0] < 0.4);
    }

    #[test]
    fn the_landscape_around_leaves_a_hole_where_the_detailed_scene_stands() {
        let wide = Area::around(0.0, 0.0, 1000.0);
        let mut terrain = Grid::new(&wide, 100.0);
        terrain.fill_holes(150.0);
        let scene = Area::around(0.0, 0.0, 200.0);

        let horizon = horizon(&wide, &terrain, RgbImage::new(2, 2), &scene, [0.0, 0.0, 100.0]);

        let full = (terrain.columns() - 1) * (terrain.rows() - 1) * 2;
        assert!(horizon.triangles.len() < full);
        assert!(horizon.triangles.iter().flatten().all(|&vertex| (horizon.positions[vertex as usize][2] - 49.5).abs() < 0.01));
        let in_hole = |[east, north, _]: [f32; 3]| east.abs() < 150.0 && north.abs() < 150.0;
        assert!(horizon.triangles.iter().all(|triangle| !triangle.iter().all(|&vertex| in_hole(horizon.positions[vertex as usize]))));
    }

    #[test]
    fn a_building_edge_becomes_a_facade_wall_and_darkens_the_street_at_its_foot() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([255, 0, 0]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x < 0.0 { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &photo, &[], &area);

        assert!(!walls(&mesh).is_empty());
        assert!(walls(&mesh).iter().all(|position| position[0].abs() < 1.0));
        let light_at = |x: f32| {
            let distance = |position: &[f32; 3]| (position[0] - x).hypot(position[1] - 0.25);
            mesh.ground_positions
                .iter()
                .zip(&mesh.ground_colors)
                .filter(|(position, _)| position[2].abs() < 0.01)
                .min_by(|a, b| distance(a.0).total_cmp(&distance(b.0)))
                .map(|(_, color)| color[0])
                .unwrap()
        };
        assert!(light_at(0.75) < light_at(8.75) - 0.1);
    }

    #[test]
    fn a_step_inside_the_roof_is_clad_in_zinc_while_the_street_facades_get_a_door_and_windows() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let inside = x.abs() < 6.0 && y.abs() < 6.0;
                let (z, class) = match (inside, x < 0.0) {
                    (true, true) => (15.0, 6),
                    (true, false) => (9.0, 6),
                    _ => (0.0, 2),
                };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let flats = Building {
            rings: outline,
            kind: Kind::Home,
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        };
        let buildings = [flats];

        let mesh = build(&Relief::measure(&points, &photo, &buildings, &area), &photo, &buildings, &area);

        let heights = |openings: Openings| -> Vec<f32> {
            mesh.facades
                .iter()
                .filter(|facade| facade.look.openings == openings)
                .flat_map(|facade| facade.positions.iter().map(|position| position[2]))
                .collect()
        };
        let zinc = heights(Openings::Zinc);
        assert!(!zinc.is_empty() && zinc.iter().all(|&z| z > 8.9));
        assert!(heights(Openings::Entrance).iter().any(|&z| z < 1.0));
        assert!(heights(Openings::Windows).iter().all(|&z| z > 2.99));
    }

    #[test]
    fn walls_stand_straight_on_the_building_outline_instead_of_in_steps() {
        let area = Area::around(0.0, 0.0, 20.0);
        let (sin, cos) = 0.5_f64.sin_cos();
        let turn = |x: f64, y: f64| [x * cos - y * sin, x * sin + y * cos];
        let outline = vec![vec![turn(-6.0, -6.0), turn(6.0, -6.0), turn(6.0, 6.0), turn(-6.0, 6.0), turn(-6.0, -6.0)]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let [along, across] = [x * cos + y * sin, -x * sin + y * cos];
                let inside = along.abs() < 6.0 && across.abs() < 6.0;
                let (z, class) = if inside { (10.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let buildings = [Building { rings: outline, ..Building::default() }];

        let mesh = build(&Relief::measure(&points, &photo, &buildings, &area), &photo, &buildings, &area);

        assert!(!walls(&mesh).is_empty());
        let off_the_outline: Vec<[f64; 2]> = walls(&mesh)
            .iter()
            .map(|position| {
                [
                    position[0] as f64 * cos + position[1] as f64 * sin,
                    -(position[0] as f64) * sin + position[1] as f64 * cos,
                ]
            })
            .filter(|[along, across]| (along.abs() - 6.0).hypot(across.abs() - 6.0) > 0.75)
            .filter(|[along, across]| (along.abs() - 6.0).abs() >= 0.01 && (across.abs() - 6.0).abs() >= 0.01)
            .collect();
        assert!(off_the_outline.is_empty(), "wall corners off the outline: {off_the_outline:?}");
    }

    #[test]
    fn a_tall_block_gets_a_cornice_and_a_zinc_mansard_on_its_top_floor() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 { (15.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let block = Building {
            rings: outline,
            kind: Kind::Home,
            floors: Some(5.0),
            height: Some(15.0),
            ..Building::default()
        };
        let buildings = [block];

        let mesh = build(&Relief::measure(&points, &photo, &buildings, &area), &photo, &buildings, &area);

        let heights = |openings: Openings| -> Vec<f32> {
            mesh.facades
                .iter()
                .filter(|facade| facade.look.openings == openings)
                .flat_map(|facade| facade.positions.iter().map(|position| position[2]))
                .collect()
        };
        let mansard = heights(Openings::Mansard);
        let cornice = heights(Openings::Blind);
        assert!(!mansard.is_empty() && mansard.iter().all(|&z| z >= 11.99));
        assert!(!cornice.is_empty() && cornice.iter().all(|&z| (11.49..=12.01).contains(&z)));
        assert!(heights(Openings::Windows).iter().all(|&z| (2.99..=11.51).contains(&z)));
    }

    #[test]
    fn shopfronts_fill_the_ground_floor_and_windows_the_floors_above() {
        let area = Area::around(0.0, 0.0, 20.0);
        let outline = vec![vec![[-6.0, -6.0], [6.0, -6.0], [6.0, 6.0], [-6.0, 6.0], [-6.0, -6.0]]];
        let mut points = Vec::new();
        for i in 0..160 {
            for j in 0..160 {
                let x = -20.0 + (i as f64 + 0.5) * 0.25;
                let y = -20.0 + (j as f64 + 0.5) * 0.25;
                let (z, class) = if x.abs() < 6.0 && y.abs() < 6.0 { (9.0, 6) } else { (0.0, 2) };
                points.push(LidarPoint { position: [x, y, z], class });
            }
        }
        let photo = RgbImage::from_pixel(160, 160, Rgb([200, 200, 200]));
        let shop = Building {
            rings: outline,
            kind: Kind::Shop,
            floors: Some(3.0),
            height: Some(9.0),
            ..Building::default()
        };
        let buildings = [shop];

        let mesh = build(&Relief::measure(&points, &photo, &buildings, &area), &photo, &buildings, &area);

        let heights = |openings: Openings| -> Vec<f32> {
            mesh.facades
                .iter()
                .filter(|facade| facade.look.openings == openings)
                .flat_map(|facade| facade.positions.iter().map(|position| position[2]))
                .collect()
        };
        let shopfronts = heights(Openings::Shopfront);
        let windows = heights(Openings::Windows);
        assert!(!shopfronts.is_empty() && shopfronts.iter().all(|&z| z <= 3.01));
        assert!(!windows.is_empty() && windows.iter().all(|&z| z >= 2.99));
    }

    #[test]
    fn flat_ground_is_drawn_with_few_large_triangles_on_a_plinth_that_closes_its_edges() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([128, 128, 128]));
        let points: Vec<LidarPoint> = (0..80)
            .flat_map(|i| (0..80).map(move |j| (i, j)))
            .map(|(i, j)| LidarPoint {
                position: [-10.0 + (i as f64 + 0.5) * 0.25, -10.0 + (j as f64 + 0.5) * 0.25, 0.0],
                class: 2,
            })
            .collect();

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &photo, &[], &area);

        let area_drawn: f32 = mesh
            .ground_triangles
            .iter()
            .map(|triangle| {
                let [a, b, c] = triangle.map(|index| mesh.ground_positions[index as usize]);
                ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0
            })
            .sum();
        assert!(mesh.ground_triangles.len() < 200);
        assert!((area_drawn - 400.0).abs() < 0.1);
        let below: Vec<_> = mesh.painted_positions.iter().filter(|position| position[2] < -2.9).collect();
        assert!(below.iter().all(|position| position[0].abs() > 9.0 || position[1].abs() > 9.0));
        assert!(below.iter().any(|position| position[0] < -9.0) && below.iter().any(|position| position[0] > 9.0));
        assert!(below.iter().any(|position| position[1] < -9.0) && below.iter().any(|position| position[1] > 9.0));
    }

    #[test]
    fn a_tree_stands_on_the_ground_as_a_trunk_and_a_crown_colored_like_its_top_on_the_photo() {
        let area = Area::around(0.0, 0.0, 10.0);
        let photo = RgbImage::from_pixel(100, 100, Rgb([60, 110, 50]));
        let mut points = Vec::new();
        for i in 0..80 {
            for j in 0..80 {
                let x = -10.0 + (i as f64 + 0.5) * 0.25;
                let y = -10.0 + (j as f64 + 0.5) * 0.25;
                points.push(LidarPoint { position: [x, y, 0.0], class: 2 });
                let distance = x.hypot(y);
                if distance < 3.0 {
                    points.push(LidarPoint { position: [x, y, 10.0 - distance], class: 5 });
                }
            }
        }

        let mesh = build(&Relief::measure(&points, &photo, &[], &area), &photo, &[], &area);

        assert!(mesh.ground_positions.iter().all(|position| position[2].abs() < 0.01));
        assert!(mesh.painted_positions.iter().any(|position| position[2] > 9.0));
        assert!(mesh.painted_colors.iter().any(|color| color[1] > color[0] && color[1] > color[2]));
    }
}
