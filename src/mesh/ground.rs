use super::{LAMP_REACH, Mesh, paint};
use crate::geo::grid::Grid;
use crate::relief::Lamp;
use std::f64::consts::PI;
use std::ops::Range;

pub(super) fn cells_near_lamps(
    lamps: &[Lamp],
    first: [f64; 3],
    step: f64,
    columns: usize,
    rows: usize,
) -> Vec<bool> {
    let (cell_columns, cell_rows) = (columns - 1, rows - 1);
    let mut near = vec![false; cell_columns * cell_rows];
    let reach = ((LAMP_REACH as f64 + 1.0) / step).ceil() as i64;
    for lamp in lamps {
        let column = ((lamp.x - first[0]) / step).floor() as i64;
        let row = ((lamp.y - first[1]) / step).floor() as i64;
        for c in column - reach..=column + reach {
            for r in row - reach..=row + reach {
                if c >= 0 && r >= 0 && (c as usize) < cell_columns && (r as usize) < cell_rows {
                    near[r as usize * cell_columns + c as usize] = true;
                }
            }
        }
    }
    near
}

pub(super) fn merge_flat_ground(
    mesh: &mut Mesh,
    columns: usize,
    rows: usize,
    ground_cells: &[bool],
    keep_fine: &[bool],
) {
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
                while end_column < cell_columns && end_column - column < 48 && flat(end_column, row)
                {
                    end_column += 1;
                }
                while end_row < cell_rows
                    && end_row - row < 48
                    && (column..end_column).all(|c| flat(c, end_row))
                {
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
            let [a, b, c, d] = [
                vertex(column, row),
                vertex(column + 1, row),
                vertex(column + 1, row + 1),
                vertex(column, row + 1),
            ]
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
        let average = |values: [[f32; 3]; 4]| {
            [0, 1, 2].map(|k| values.iter().map(|value| value[k]).sum::<f32>() / 4.0)
        };
        mesh.ground_positions
            .push(average(corners.map(|index| mesh.ground_positions[index])));
        mesh.ground_colors
            .push(average(corners.map(|index| mesh.ground_colors[index])));
        let uvs = corners.map(|index| mesh.ground_uvs[index]);
        mesh.ground_uvs
            .push([0, 1].map(|k| uvs.iter().map(|uv| uv[k]).sum::<f32>() / 4.0));

        let ring: Vec<u32> = (column..end_column)
            .map(|c| vertex(c, row))
            .chain((row..end_row).map(|r| vertex(end_column, r)))
            .chain((column + 1..=end_column).rev().map(|c| vertex(c, end_row)))
            .chain((row + 1..=end_row).rev().map(|r| vertex(column, r)))
            .map(|index| index as u32)
            .collect();
        for (index, &from) in ring.iter().enumerate() {
            mesh.ground_triangles
                .push([center, from, ring[(index + 1) % ring.len()]]);
        }
    }
}

pub(super) fn drop_unused_ground_vertices(mesh: &mut Mesh) {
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

pub(super) fn openness(surface: &Grid, x: f64, y: f64, z: f64) -> f64 {
    let blocked: f64 = (0..8)
        .map(|direction| {
            let angle = direction as f64 * PI / 4.0;
            let steepest = [1.0, 2.0, 4.0, 8.0]
                .iter()
                .map(|&distance| {
                    (surface.at(x + angle.cos() * distance, y + angle.sin() * distance) - z)
                        / distance
                })
                .filter(|slope| !slope.is_nan())
                .fold(0.0, f64::max);
            steepest.atan() / (PI / 2.0)
        })
        .sum();
    (1.0 - 0.6 * blocked / 8.0).clamp(0.5, 1.0)
}

pub(super) fn plinth_border(columns: usize, cell_columns: Range<usize>, cell_rows: Range<usize>) -> Vec<usize> {
    if cell_columns.is_empty() || cell_rows.is_empty() {
        return Vec::new();
    }
    let (left, right) = (cell_columns.start, cell_columns.end);
    let (bottom, top) = (cell_rows.start, cell_rows.end);
    let vertex = |column: usize, row: usize| row * columns + column;
    (left..right)
        .map(|column| vertex(column, bottom))
        .chain((bottom..top).map(|row| vertex(right, row)))
        .chain((left + 1..=right).rev().map(|column| vertex(column, top)))
        .chain((bottom + 1..=top).rev().map(|row| vertex(left, row)))
        .collect()
}

pub(super) fn add_plinth(
    mesh: &mut Mesh,
    columns: usize,
    cell_columns: Range<usize>,
    cell_rows: Range<usize>,
    lowered: impl Fn(usize) -> Option<f32>,
) {
    if cell_columns.is_empty() || cell_rows.is_empty() {
        return;
    }
    let base = -3.0;
    let (left, right) = (cell_columns.start, cell_columns.end);
    let (bottom, top) = (cell_rows.start, cell_rows.end);
    let border = plinth_border(columns, cell_columns, cell_rows);

    let first = mesh.painted_positions.len() as u32;
    for &index in &border {
        let [x, y, z] = mesh.ground_positions[index];
        paint(mesh, [x, y, lowered(index).unwrap_or(z)], [95.0, 88.0, 78.0]);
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
    let (width, height) = (right - left, top - bottom);
    let corners = [0, width, width + height, 2 * width + height]
        .map(|corner| first + 2 * corner as u32 + 1);
    mesh.painted_triangles
        .push([corners[0], corners[2], corners[1]]);
    mesh.painted_triangles
        .push([corners[0], corners[3], corners[2]]);
}
