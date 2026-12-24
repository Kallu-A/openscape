pub mod colors;
pub mod stand_in;

use crate::geo::area::Area;
use crate::net::range_reader::RangeReader;
use copc_rs::{Bounds, BoundsSelection, CopcReader, LodSelection, Vector};

pub struct LidarPoint {
    pub position: [f64; 3],
    pub class: u8,
}

pub fn read_points(url: &str, area: &Area) -> crate::Result<Vec<LidarPoint>> {
    let mut reader = CopcReader::new(RangeReader::open(url)?)?;
    let tile = reader.header().bounds();
    let bounds = Bounds {
        min: Vector {
            x: area.min_x,
            y: area.min_y,
            z: tile.min.z,
        },
        max: Vector {
            x: area.max_x,
            y: area.max_y,
            z: tile.max.z,
        },
    };
    let mut points = Vec::new();
    for point in reader.points(LodSelection::All, BoundsSelection::Within(bounds))? {
        let point = point?;
        let class = u8::from(point.classification);
        if matches!(class, 7 | 18 | 65 | 66) {
            continue;
        }
        points.push(LidarPoint {
            position: [point.x, point.y, point.z],
            class,
        });
    }
    Ok(points)
}
