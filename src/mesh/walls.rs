use super::{FacadeSurface, Mesh, local};
use crate::buildings::Material;
use crate::buildings::facades::{Look, Openings, Style};
use crate::buildings::outlines::Outlines;
use crate::photo::sunlight;
use crate::relief::Relief;
use std::collections::HashMap;

const CORNICE: f64 = 0.5;
const FLOOR_TOLERANCE: f64 = 0.01;
const NARROWEST_WINDOWED_WALL: f64 = 1.8;
const HIGHEST_STREET_FOOT: f64 = 4.0;
pub(super) const INNER_FACADE_FLOORS: f64 = 1.5;
const EAVE_INSET: f64 = 0.75;
const WALL_STEP: f64 = 1.5;
const ROOF_STEP: f64 = 3.0;
const EDGE_STEP: f64 = 0.8;
const EDGE_REACH: f64 = 1.5;
const OUTLINE_REACH: f64 = 1.0;
const EAVE_REACH: i32 = 4;
const CUT_FACE_HEIGHT: f64 = 2.5;

pub(super) struct Walls<'a> {
    pub(super) relief: &'a Relief,
    pub(super) outlines: &'a Outlines,
    pub(super) styles: &'a [Style],
    pub(super) bases: &'a [f64],
    pub(super) corners: &'a [[f64; 3]],
    pub(super) placed: &'a [[f64; 3]],
    pub(super) origin: [f64; 3],
}

impl Walls<'_> {
    pub(super) fn add(&self, mesh: &mut Mesh, quad: [usize; 4]) -> bool {
        let (relief, corners, placed, origin) =
            (self.relief, self.corners, self.placed, self.origin);
        let surface = &relief.surface;
        let heights = quad.map(|index| corners[index][2]);
        let highest = (0..4)
            .max_by(|&a, &b| heights[a].total_cmp(&heights[b]))
            .unwrap_or(0);
        let rise = heights[highest] - heights.iter().copied().fold(f64::INFINITY, f64::min);
        let middle = [0, 1, 2]
            .map(|axis| quad.iter().map(|&index| corners[index][axis]).sum::<f64>() / 4.0);
        let owners = quad.map(|index| relief.buildings.at(corners[index][0], corners[index][1]));
        let inside_one_roof = !owners[0].is_nan()
            && owners.iter().all(|&owner| owner == owners[0])
            && self
                .outlines
                .distance([middle[0], middle[1]])
                .is_none_or(|distance| distance > OUTLINE_REACH);
        let near_outline = self
            .outlines
            .distance([middle[0], middle[1]])
            .is_some_and(|distance| distance < EDGE_REACH);
        let step = if inside_one_roof {
            ROOF_STEP
        } else if near_outline {
            EDGE_STEP
        } else {
            WALL_STEP
        };

        let wall = (rise > step).then(|| {
            let [x, y, _] = corners[quad[highest]];
            let east =
                surface.at(middle[0] + 1.5, middle[1]) - surface.at(middle[0] - 1.5, middle[1]);
            let north =
                surface.at(middle[0], middle[1] + 1.5) - surface.at(middle[0], middle[1] - 1.5);
            let length = east.hypot(north);
            let facing = (length > 0.5).then(|| [-east / length, -north / length]);
            ([x, y], middle, facing)
        });
        let Some(([x, y], middle, facing)) = wall else {
            return false;
        };
        let building = relief.building_at(x, y);
        let default_style = Style::of(None);
        let style = building.map_or(&default_style, |index| &self.styles[index]);
        let base = building
            .map(|index| self.bases[index])
            .filter(|base| base.is_finite())
            .unwrap_or_else(|| relief.ground.at(middle[0], middle[1]));
        let edge = self.outlines.edge_near([middle[0], middle[1]]);
        let (start, along, facing, bay_width, narrow, extent) =
            match edge {
                Some([a, b]) if (b[0] - a[0]).hypot(b[1] - a[1]) > 0.0 => {
                    let length = (b[0] - a[0]).hypot(b[1] - a[1]);
                    let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
                    let away_from_roof = (middle[0] - x) * along[1] - (middle[1] - y) * along[0];
                    let side = if away_from_roof < 0.0 { -1.0 } else { 1.0 };
                    (
                        a,
                        along,
                        Some([side * along[1], -side * along[0]]),
                        fitted_bay(length, style.bay_width),
                        length < NARROWEST_WINDOWED_WALL,
                        length,
                    )
                }
                _ => (
                    [origin[0], origin[1]],
                    facing.map_or([1.0, 0.0], |[east, north]| [-north, east]),
                    facing,
                    style.bay_width,
                    false,
                    0.0,
                ),
            };
        let color = relief
            .facade_at(x, y)
            .map(|channel| channel * sunlight(facing) * style.tint);
        let zinc = [125.0, 132.0, 140.0].map(|channel| channel * sunlight(facing));
        let cornice = color.map(|channel| (channel * 1.15).min(255.0));

        let quad_corners = quad.map(|index| placed[index]);
        let foot = quad_corners
            .iter()
            .map(|corner| corner[2])
            .fold(f64::INFINITY, f64::min);
        let top = heights[highest];
        let street_facade =
            foot - relief.ground.at(middle[0], middle[1]) < HIGHEST_STREET_FOOT && top - foot >= 4.0;
        let on_outline = self
            .outlines
            .distance([middle[0], middle[1]])
            .is_some_and(|distance| distance < 0.6);
        let flats = style.look.openings == Openings::Windows;

        let mut pieces = Vec::new();
        if street_facade && flats {
            let eave = facing
                .filter(|_| extent > 0.0)
                .and_then(|[out_east, out_north]| {
                    let here = (middle[0] - start[0]) * along[0] + (middle[1] - start[1]) * along[1];
                    let mut tops: Vec<f64> = (-EAVE_REACH..=EAVE_REACH)
                        .map(|step| (here + step as f64).clamp(0.0, extent))
                        .map(|offset| {
                            surface.at(
                                start[0] + along[0] * offset - out_east * EAVE_INSET,
                                start[1] + along[1] * offset - out_north * EAVE_INSET,
                            )
                        })
                        .filter(|height| !height.is_nan())
                        .collect();
                    tops.sort_by(f64::total_cmp);
                    tops.get(tops.len() / 4).copied()
                })
                .filter(|&eave| eave > base + style.floor_height + CORNICE)
                .map_or(top, |eave| eave.min(top));
            pieces = storeys(style, &quad_corners, base, eave, Shades { color, cornice, zinc });
        } else if street_facade {
            pieces.push(Piece {
                look: style.look,
                polygon: quad_corners.to_vec(),
                color,
                bottom: base,
            });
        } else if on_outline || building.is_none() {
            pieces.push(Piece {
                look: style.look.with_openings(Openings::Blind),
                polygon: quad_corners.to_vec(),
                color,
                bottom: base,
            });
        } else if top - foot >= INNER_FACADE_FLOORS * style.floor_height {
            pieces.push(Piece {
                look: style.look,
                polygon: quad_corners.to_vec(),
                color,
                bottom: base,
            });
        } else {
            pieces.push(Piece {
                look: Look::plain(Openings::Zinc, Material::Render),
                polygon: quad_corners.to_vec(),
                color: zinc,
                bottom: base,
            });
        }

        let layout = Layout {
            start,
            along,
            bay_width,
            floor_height: style.floor_height,
            base,
            narrow,
        };
        lay(mesh, pieces, &layout, origin);
        true
    }

    pub(super) fn add_cut_faces(&self, mesh: &mut Mesh, border: &[usize]) -> HashMap<usize, f32> {
        let (relief, corners, placed, origin) = (self.relief, self.corners, self.placed, self.origin);
        let cut = |index: usize| {
            let [x, y, z] = corners[index];
            let building = relief.building_at(x, y)?;
            let foot = Some(self.bases[building])
                .filter(|base| base.is_finite())
                .unwrap_or_else(|| relief.ground.smooth_at(x, y));
            (z - foot > CUT_FACE_HEIGHT).then_some((building, foot))
        };
        let mut lowered = HashMap::new();
        for (position, &from) in border.iter().enumerate() {
            let to = border[(position + 1) % border.len()];
            let (from_cut, to_cut) = (cut(from), cut(to));
            let Some((building, _)) = from_cut.or(to_cut) else {
                continue;
            };
            let bottom_of = |index: usize, cut: Option<(usize, f64)>| cut.map_or(placed[index][2], |(_, foot)| foot);
            let [a, b] = [placed[from], placed[to]];
            let length = (b[0] - a[0]).hypot(b[1] - a[1]);
            if length == 0.0 {
                continue;
            }
            let along = [(b[0] - a[0]) / length, (b[1] - a[1]) / length];
            let middle = [(a[0] + b[0]) / 2.0 - origin[0], (a[1] + b[1]) / 2.0 - origin[1]];
            let outward = if along[1] * middle[0] - along[0] * middle[1] >= 0.0 {
                [along[1], -along[0]]
            } else {
                [-along[1], along[0]]
            };
            let style = &self.styles[building];
            let color = relief
                .facade_at(a[0], a[1])
                .map(|channel| channel * sunlight(Some(outward)) * style.tint);
            let base = bottom_of(from, from_cut).min(bottom_of(to, to_cut));
            let polygon = vec![
                [a[0], a[1], bottom_of(from, from_cut)],
                [b[0], b[1], bottom_of(to, to_cut)],
                b,
                a,
            ];
            let layout = Layout {
                start: [origin[0], origin[1]],
                along,
                bay_width: style.bay_width,
                floor_height: style.floor_height,
                base,
                narrow: false,
            };
            lay(mesh, vec![Piece { look: style.look, polygon, color, bottom: base }], &layout, origin);
            for (index, cut) in [(from, from_cut), (to, to_cut)] {
                if let Some((_, foot)) = cut {
                    lowered.insert(index, (foot - origin[2]) as f32);
                }
            }
        }
        lowered
    }
}

pub(super) struct Shades {
    pub(super) color: [f64; 3],
    pub(super) cornice: [f64; 3],
    pub(super) zinc: [f64; 3],
}

pub(super) fn storeys(style: &Style, polygon: &[[f64; 3]], base: f64, eave: f64, shades: Shades) -> Vec<Piece> {
    let Shades { color, cornice, zinc } = shades;
    let mut pieces = Vec::new();
    let ground_floor = base + style.floor_height;
    let street = if style.shops {
        Openings::Shopfront
    } else {
        Openings::Entrance
    };
    let (below, above) = split_at_height(polygon, ground_floor);
    pieces.push(Piece {
        look: style.look.with_openings(street),
        polygon: below,
        color,
        bottom: base,
    });
    let roof_line = if style.mansard {
        eave - style.floor_height
    } else {
        eave
    };
    let whole_floors = ((roof_line - ground_floor + FLOOR_TOLERANCE) / style.floor_height).floor();
    let last_floor = ground_floor + whole_floors * style.floor_height;
    let band_from = if roof_line - last_floor >= CORNICE {
        last_floor
    } else {
        roof_line - CORNICE
    };
    if band_from > ground_floor + 0.01 {
        let (floors, rest) = split_at_height(&above, band_from);
        let (band, roof) = split_at_height(&rest, roof_line);
        pieces.push(Piece {
            look: style.look,
            polygon: floors,
            color,
            bottom: base,
        });
        pieces.push(Piece {
            look: Look::plain(Openings::Blind, Material::Render),
            polygon: band,
            color: cornice,
            bottom: base,
        });
        pieces.push(if style.mansard {
            Piece {
                look: Look::plain(Openings::Mansard, Material::Render),
                polygon: roof,
                color: zinc,
                bottom: roof_line,
            }
        } else {
            Piece {
                look: style.look.with_openings(Openings::Blind),
                polygon: roof,
                color,
                bottom: base,
            }
        });
    } else {
        pieces.push(Piece {
            look: Look::plain(Openings::Blind, Material::Render),
            polygon: above,
            color: cornice,
            bottom: base,
        });
    }
    pieces
}

pub(super) struct Layout {
    pub(super) start: [f64; 2],
    pub(super) along: [f64; 2],
    pub(super) bay_width: f64,
    pub(super) floor_height: f64,
    pub(super) base: f64,
    pub(super) narrow: bool,
}

pub(super) fn lay(mesh: &mut Mesh, pieces: Vec<Piece>, layout: &Layout, origin: [f64; 3]) {
    for Piece {
        look,
        polygon,
        color,
        bottom,
    } in pieces
    {
        let span = polygon
            .iter()
            .map(|corner| corner[2])
            .fold(f64::NEG_INFINITY, f64::max)
            - polygon
                .iter()
                .map(|corner| corner[2])
                .fold(f64::INFINITY, f64::min);
        if polygon.len() < 3 || span < 0.01 {
            continue;
        }
        let windowed = matches!(
            look.openings,
            Openings::Windows | Openings::Shopfront | Openings::Entrance | Openings::Lancets
        );
        let look = if layout.narrow && windowed {
            look.with_openings(Openings::Blind)
        } else {
            look
        };
        let (bays, floors) = look.openings.tile();
        let facade = facade_surface(&mut mesh.facades, look);
        let first = facade.positions.len() as u32;
        for &[px, py, pz] in &polygon {
            let occlusion = 0.7 + 0.3 * ((pz - layout.base) / 8.0).clamp(0.0, 1.0);
            let across = (px - layout.start[0]) * layout.along[0] + (py - layout.start[1]) * layout.along[1];
            facade.positions.push(local([px, py, pz], origin));
            facade.uvs.push([
                (across / (layout.bay_width * bays as f64)) as f32,
                (-(pz - bottom) / (layout.floor_height * floors as f64)) as f32,
            ]);
            facade.colors.push(
                color.map(|channel| (channel * occlusion / 255.0).clamp(0.0, 1.0) as f32),
            );
        }
        for corner in 1..polygon.len() as u32 - 1 {
            facade
                .triangles
                .push([first, first + corner, first + corner + 1]);
        }
    }
}

pub(super) fn fitted_bay(wall: f64, usual: f64) -> f64 {
    wall / (wall / usual).round().max(1.0)
}

pub fn without_openings(mesh: &mut Mesh) {
    for surface in std::mem::take(&mut mesh.facades) {
        let openings = match surface.look.openings {
            Openings::Mansard | Openings::Zinc => Openings::Zinc,
            _ => Openings::Blind,
        };
        let look = Look::plain(openings, surface.look.material);
        let ((old_bays, old_floors), (bays, floors)) = (surface.look.openings.tile(), openings.tile());
        let stretch = [old_bays as f32 / bays as f32, old_floors as f32 / floors as f32];
        let bare = facade_surface(&mut mesh.facades, look);
        let first = bare.positions.len() as u32;
        bare.positions.extend(surface.positions);
        bare.uvs.extend(surface.uvs.into_iter().map(|[u, v]| [u * stretch[0], v * stretch[1]]));
        bare.colors.extend(surface.colors);
        bare.triangles.extend(surface.triangles.into_iter().map(|triangle| triangle.map(|vertex| vertex + first)));
    }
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

pub(super) struct Piece {
    pub(super) look: Look,
    pub(super) polygon: Vec<[f64; 3]>,
    pub(super) color: [f64; 3],
    pub(super) bottom: f64,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wall_gets_a_whole_number_of_bays_close_to_the_usual_width() {
        assert_eq!(fitted_bay(12.0, 3.0), 3.0);
        assert!((fitted_bay(13.0, 3.0) - 3.25).abs() < 1e-9);
        assert!((fitted_bay(2.0, 3.0) - 2.0).abs() < 1e-9);
        let bays = 13.0 / fitted_bay(13.0, 3.0);
        assert!((bays - bays.round()).abs() < 1e-9);
    }
}
