use crate::geo::area::Area;

pub const FINE_CELL: f64 = 0.5;

#[derive(Clone)]
pub struct Grid {
    min_x: f64,
    min_y: f64,
    cell: f64,
    columns: usize,
    rows: usize,
    values: Vec<f64>,
}

impl Grid {
    pub fn new(area: &Area, cell: f64) -> Self {
        let columns = ((area.max_x - area.min_x) / cell).ceil() as usize + 1;
        let rows = ((area.max_y - area.min_y) / cell).ceil() as usize + 1;
        Self {
            min_x: area.min_x,
            min_y: area.min_y,
            cell,
            columns,
            rows,
            values: vec![f64::NAN; columns * rows],
        }
    }

    fn index(&self, x: f64, y: f64) -> Option<usize> {
        let column = ((x - self.min_x) / self.cell).floor();
        let row = ((y - self.min_y) / self.cell).floor();
        if column < 0.0 || row < 0.0 || column >= self.columns as f64 || row >= self.rows as f64 {
            return None;
        }
        Some(row as usize * self.columns + column as usize)
    }

    pub fn at(&self, x: f64, y: f64) -> f64 {
        self.index(x, y)
            .map_or(f64::NAN, |index| self.values[index])
    }

    pub fn set(&mut self, x: f64, y: f64, value: f64) {
        if let Some(index) = self.index(x, y) {
            self.values[index] = value;
        }
    }

    pub fn raise(&mut self, x: f64, y: f64, z: f64) {
        if let Some(index) = self.index(x, y)
            && (self.values[index].is_nan() || self.values[index] < z)
        {
            self.values[index] = z;
        }
    }

    pub fn lower(&mut self, x: f64, y: f64, z: f64) {
        if let Some(index) = self.index(x, y)
            && (self.values[index].is_nan() || self.values[index] > z)
        {
            self.values[index] = z;
        }
    }

    pub fn cell_centers(&self) -> impl Iterator<Item = (f64, f64)> + '_ {
        (0..self.rows).flat_map(move |row| {
            (0..self.columns).map(move |column| {
                (
                    self.min_x + (column as f64 + 0.5) * self.cell,
                    self.min_y + (row as f64 + 0.5) * self.cell,
                )
            })
        })
    }

    pub fn cell_centers_between(
        &self,
        low: [f64; 2],
        high: [f64; 2],
    ) -> impl Iterator<Item = (f64, f64)> + '_ {
        let first =
            |value: f64, origin: f64| ((value - origin) / self.cell).floor().max(0.0) as usize;
        let after = |value: f64, origin: f64, count: usize| {
            (((value - origin) / self.cell).floor() + 1.0).clamp(0.0, count as f64) as usize
        };
        let columns = first(low[0], self.min_x)..after(high[0], self.min_x, self.columns);
        let rows = first(low[1], self.min_y)..after(high[1], self.min_y, self.rows);
        rows.flat_map(move |row| {
            columns.clone().map(move |column| {
                (
                    self.min_x + (column as f64 + 0.5) * self.cell,
                    self.min_y + (row as f64 + 0.5) * self.cell,
                )
            })
        })
    }

    pub fn smooth_at(&self, x: f64, y: f64) -> f64 {
        let across = (x - self.min_x) / self.cell - 0.5;
        let up = (y - self.min_y) / self.cell - 0.5;
        let (column, row) = (across.floor(), up.floor());
        let value = |column: f64, row: f64| {
            let column = column.clamp(0.0, (self.columns - 1) as f64) as usize;
            let row = row.clamp(0.0, (self.rows - 1) as f64) as usize;
            self.values[row * self.columns + column]
        };
        let (east, north) = (across - column, up - row);
        let south_side = value(column, row) * (1.0 - east) + value(column + 1.0, row) * east;
        let north_side = value(column, row + 1.0) * (1.0 - east) + value(column + 1.0, row + 1.0) * east;
        south_side * (1.0 - north) + north_side * north
    }

    pub fn cell_size(&self) -> f64 {
        self.cell
    }

    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    pub fn fill_holes(&mut self, fallback: f64) {
        if self.values.iter().all(|value| value.is_nan()) {
            self.values.fill(fallback);
            return;
        }
        let (columns, rows) = (self.columns, self.rows);
        let around = move |index: usize| {
            let (row, column) = (index / columns, index % columns);
            (row.saturating_sub(1)..(row + 2).min(rows)).flat_map(move |neighbor_row| {
                (column.saturating_sub(1)..(column + 2).min(columns))
                    .map(move |neighbor_column| neighbor_row * columns + neighbor_column)
            })
        };
        let mut edge: Vec<usize> = (0..self.values.len())
            .filter(|&index| {
                self.values[index].is_nan()
                    && around(index).any(|neighbor| !self.values[neighbor].is_nan())
            })
            .collect();
        while !edge.is_empty() {
            let filled: Vec<f64> = edge
                .iter()
                .map(|&index| {
                    let (sum, count) = around(index)
                        .map(|neighbor| self.values[neighbor])
                        .filter(|value| !value.is_nan())
                        .fold((0.0, 0), |(sum, count), value| (sum + value, count + 1));
                    sum / count as f64
                })
                .collect();
            for (&index, value) in edge.iter().zip(filled) {
                self.values[index] = value;
            }
            let mut next: Vec<usize> = edge
                .iter()
                .flat_map(|&index| around(index))
                .filter(|&neighbor| self.values[neighbor].is_nan())
                .collect();
            next.sort_unstable();
            next.dedup();
            edge = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_height_slopes_evenly_between_two_cells_instead_of_stepping() {
        let mut grid = Grid::new(&Area::around(0.0, 0.0, 10.0), 10.0);
        grid.set(-5.0, -5.0, 0.0);
        grid.set(5.0, -5.0, 10.0);
        grid.set(-5.0, 5.0, 0.0);
        grid.set(5.0, 5.0, 10.0);

        assert_eq!(grid.smooth_at(0.0, 0.0), 5.0);
        assert_eq!(grid.smooth_at(-5.0, 0.0), 0.0);
        assert_eq!(grid.smooth_at(2.5, -5.0), 7.5);
    }

    #[test]
    fn an_empty_cell_takes_the_height_of_its_filled_neighbors() {
        let mut grid = Grid::new(&Area::around(0.0, 0.0, 1.5), 1.0);
        grid.raise(-1.0, 0.5, 10.0);
        grid.raise(1.0, 0.5, 20.0);

        grid.fill_holes(0.0);

        assert_eq!(grid.at(0.0, 0.5), 15.0);
    }

    #[test]
    fn a_wide_hole_fills_ring_by_ring_from_its_edge() {
        let mut grid = Grid::new(&Area::around(0.0, 0.0, 3.5), 1.0);
        grid.set(-3.5, 0.5, 10.0);

        grid.fill_holes(0.0);

        assert_eq!(grid.at(0.5, 0.5), 10.0);
        assert!(grid.at(3.5, 3.5) == 10.0);
    }

    #[test]
    fn a_cell_keeps_its_highest_point() {
        let mut grid = Grid::new(&Area::around(0.0, 0.0, 1.0), 1.0);
        grid.raise(0.2, 0.2, 3.0);
        grid.raise(0.4, 0.4, 7.0);
        grid.raise(0.6, 0.6, 5.0);

        assert_eq!(grid.at(0.5, 0.5), 7.0);
    }
}
