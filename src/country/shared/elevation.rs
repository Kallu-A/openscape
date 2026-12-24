use crate::buildings::Building;
use crate::geo::area::Area;
use crate::geo::geometry::{bounds, encloses};
use crate::geo::grid::Grid;
use crate::lidar::LidarPoint;
use crate::net::http::get;
use std::io::Cursor;

const NO_DATA_BELOW: f64 = -1000.0;
const NO_DATA_ABOVE: f64 = 10_000.0;
const GROUND: u8 = 2;
const LOOSE: u8 = 1;
const CROWN: u8 = 5;
const BUILDING: u8 = 6;
const ABOVE_GROUND: f64 = 0.3;
const TREE_ABOVE_GROUND: f64 = 2.5;

pub struct Coverage {
    pub url: &'static str,
    pub name: &'static str,
    pub crs: &'static str,
    pub format: &'static str,
}

pub fn heights_from(bytes: &[u8]) -> crate::Result<((u32, u32), Vec<f32>)> {
    let mut decoder = tiff::decoder::Decoder::new(Cursor::new(bytes))?;
    let size = decoder.dimensions()?;
    match decoder.read_image()? {
        tiff::decoder::DecodingResult::F32(heights) => Ok((size, heights)),
        tiff::decoder::DecodingResult::F64(heights) => Ok((size, heights.into_iter().map(|height| height as f32).collect())),
        _ => Err("the elevation tile does not hold floating point heights".into()),
    }
}

pub struct Sheet {
    columns: usize,
    rows: usize,
    west: f64,
    south: f64,
    cell: f64,
    heights: Vec<f32>,
}

impl Sheet {
    pub fn at(&self, x: f64, y: f64) -> f64 {
        let (column, row_from_south) = (((x - self.west) / self.cell).floor(), ((y - self.south) / self.cell).floor());
        if column < 0.0 || row_from_south < 0.0 || column >= self.columns as f64 || row_from_south >= self.rows as f64 {
            return f64::NAN;
        }
        let row = self.rows - 1 - row_from_south as usize;
        let height = self.heights[row * self.columns + column as usize] as f64;
        if (NO_DATA_BELOW..NO_DATA_ABOVE).contains(&height) { height } else { f64::NAN }
    }
}

pub fn ascii_sheet_from(bytes: &[u8]) -> crate::Result<Sheet> {
    let text = std::str::from_utf8(bytes)?;
    let mut words = text.split_ascii_whitespace().peekable();
    let (mut columns, mut rows, mut cell) = (0, 0, 0.0);
    let (mut west, mut south, mut centered) = (0.0, 0.0, false);
    while let Some(key) = words.next_if(|word| word.starts_with(|first: char| first.is_ascii_alphabetic())) {
        let value = words.next().ok_or("the elevation grid header is cut short")?;
        match key.to_ascii_lowercase().as_str() {
            "ncols" => columns = value.parse()?,
            "nrows" => rows = value.parse()?,
            "cellsize" => cell = value.parse()?,
            "xllcorner" => west = value.parse()?,
            "yllcorner" => south = value.parse()?,
            "xllcenter" => (west, centered) = (value.parse()?, true),
            "yllcenter" => (south, centered) = (value.parse()?, true),
            _ => {}
        }
    }
    let heights = words.map(str::parse::<f32>).collect::<Result<Vec<_>, _>>()?;
    if heights.len() != columns * rows || cell <= 0.0 {
        return Err("the elevation grid does not hold as many heights as its header says".into());
    }
    let shift = if centered { cell / 2.0 } else { 0.0 };
    Ok(Sheet { columns, rows, west: west - shift, south: south - shift, cell, heights })
}

pub fn read(coverage: &Coverage, area: &Area, cell: f64) -> crate::Result<Grid> {
    let mut grid = Grid::new(area, cell);
    let (columns, rows) = (grid.columns(), grid.rows());
    let bbox = format!("{},{},{},{}", area.min_x, area.min_y, area.min_x + columns as f64 * cell, area.min_y + rows as f64 * cell);
    let (width, height) = (columns.to_string(), rows.to_string());
    let bytes = get(
        coverage.url,
        &[
            ("SERVICE", "WCS"),
            ("VERSION", "1.0.0"),
            ("REQUEST", "GetCoverage"),
            ("COVERAGE", coverage.name),
            ("CRS", coverage.crs),
            ("BBOX", bbox.as_str()),
            ("WIDTH", width.as_str()),
            ("HEIGHT", height.as_str()),
            ("FORMAT", coverage.format),
        ],
    )?;
    let ((tiff_width, tiff_height), heights) = heights_from(&bytes)?;
    let centers: Vec<(f64, f64)> = grid.cell_centers().collect();
    for (index, (x, y)) in centers.into_iter().enumerate() {
        let (column, row) = (index % columns, rows - 1 - index / columns);
        if column < tiff_width as usize && row < tiff_height as usize {
            let value = heights[row * tiff_width as usize + column] as f64;
            if (NO_DATA_BELOW..NO_DATA_ABOVE).contains(&value) {
                grid.set(x, y, value);
            }
        }
    }
    Ok(grid)
}

pub fn points_from(surface: &Grid, terrain: &Grid, buildings: &[Building]) -> Vec<LidarPoint> {
    let boxes: Vec<([f64; 2], [f64; 2])> = buildings.iter().map(|building| bounds(&building.rings)).collect();
    let inside_a_building = |x: f64, y: f64| {
        buildings.iter().zip(&boxes).any(|(building, (low, high))| {
            (low[0]..=high[0]).contains(&x) && (low[1]..=high[1]).contains(&y) && encloses(&building.rings, x, y)
        })
    };
    let quarter = surface.cell_size() / 4.0;
    let mut points = Vec::new();
    for (x, y) in surface.cell_centers() {
        let (top, ground) = (surface.at(x, y), terrain.at(x, y));
        if top.is_nan() || ground.is_nan() {
            continue;
        }
        points.push(LidarPoint { position: [x, y, ground], class: GROUND });
        let rise = top - ground;
        let class = if rise <= ABOVE_GROUND {
            continue;
        } else if inside_a_building(x, y) {
            BUILDING
        } else if rise > TREE_ABOVE_GROUND {
            CROWN
        } else {
            LOOSE
        };
        for [dx, dy] in [[-quarter, -quarter], [quarter, -quarter], [-quarter, quarter], [quarter, quarter]] {
            points.push(LidarPoint { position: [x + dx, y + dy, top], class });
        }
    }
    points
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ascii_sheet_gives_the_height_of_the_cell_under_a_position_and_none_where_it_has_no_data() {
        let grid = b"ncols 3\nnrows 2\nxllcenter 100.5\nyllcenter 200.5\ncellsize 1.00\nnodata_value -9999\n1.5 2 -9999\n4 5.25 6\n";

        let sheet = ascii_sheet_from(grid).unwrap();

        assert_eq!(sheet.at(100.2, 201.9), 1.5);
        assert_eq!(sheet.at(101.7, 200.1), 5.25);
        assert!(sheet.at(102.5, 201.5).is_nan());
        assert!(sheet.at(99.9, 200.5).is_nan() && sheet.at(100.5, 202.1).is_nan());
    }

    #[test]
    fn the_surface_model_stands_as_roofs_inside_outlines_trees_outside_and_ground_everywhere() {
        let area = Area::around(0.0, 0.0, 5.0);
        let mut surface = Grid::new(&area, 1.0);
        let mut terrain = Grid::new(&area, 1.0);
        for (x, y) in surface.cell_centers().collect::<Vec<_>>() {
            terrain.set(x, y, 10.0);
            let top = if x < 0.0 { 18.0 } else if y > 2.0 { 16.0 } else { 10.0 };
            surface.set(x, y, top);
        }
        let house = Building {
            rings: vec![vec![[-5.0, -5.0], [0.0, -5.0], [0.0, 5.0], [-5.0, 5.0], [-5.0, -5.0]]],
            ..Building::default()
        };

        let points = points_from(&surface, &terrain, &[house]);

        let at = |x: f64, y: f64, class: u8| points.iter().find(|point| (point.position[0] - x).abs() < 0.5 && (point.position[1] - y).abs() < 0.5 && point.class == class);
        assert_eq!(at(-2.5, 0.5, BUILDING).map(|point| point.position[2]), Some(18.0));
        assert_eq!(at(2.5, 3.5, CROWN).map(|point| point.position[2]), Some(16.0));
        assert_eq!(at(2.5, -2.5, GROUND).map(|point| point.position[2]), Some(10.0));
        assert!(at(2.5, -2.5, BUILDING).is_none() && at(2.5, -2.5, CROWN).is_none());
    }
}
