use crate::building::Building;
use crate::geometry::{bounds, encloses};
use crate::grid::Grid;
use crate::http::get;
use crate::scene::{Area, LidarPoint};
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
            ("FORMAT", "GeoTIFF"),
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
