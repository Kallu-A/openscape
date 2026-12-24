use super::{Country, Facts, Place, Railway, Record, Sale, Street, Vegetation};
use crate::buildings::{Building, Kind};
use crate::geo::area::Area;
use crate::geo::geometry::Ring;
use crate::geo::grid::Grid;
use crate::lidar::LidarPoint;
use image::{Rgb, RgbImage};

pub struct Testland;

pub const CENTER: [f64; 2] = [1000.0, 2000.0];
pub const STREET: &str = "Rue de l'Essai";
pub const LATITUDE: f64 = 45.75;
pub const SOLD_AT: f64 = 5000.0;
pub const BUILT_IN: u32 = 1932;
const SPACING: f64 = 0.5;
const TREE: [f64; 2] = [1020.0, 1980.0];
const POND: ([f64; 2], [f64; 2]) = ([1035.0, 1950.0], [1055.0, 1962.0]);

struct Block {
    low: [f64; 2],
    high: [f64; 2],
    height: f64,
    floors: f64,
    kind: Kind,
}

const BLOCKS: [Block; 3] = [
    Block {
        low: [962.0, 2015.0],
        high: [974.0, 2025.0],
        height: 9.0,
        floors: 3.0,
        kind: Kind::Home,
    },
    Block {
        low: [982.0, 1985.0],
        high: [998.0, 2000.0],
        height: 15.0,
        floors: 5.0,
        kind: Kind::Shop,
    },
    Block {
        low: [1030.0, 2030.0],
        high: [1050.0, 2045.0],
        height: 20.0,
        floors: 1.0,
        kind: Kind::Worship,
    },
];

impl Block {
    fn covers(&self, x: f64, y: f64) -> bool {
        (self.low[0]..self.high[0]).contains(&x) && (self.low[1]..self.high[1]).contains(&y)
    }
}

fn overlaps(low: [f64; 2], high: [f64; 2], area: &Area) -> bool {
    low[0] < area.max_x && high[0] > area.min_x && low[1] < area.max_y && high[1] > area.min_y
}

pub fn building_count() -> usize {
    BLOCKS.len()
}

fn ground(x: f64) -> f64 {
    100.0 + 0.02 * (x - CENTER[0])
}

fn square(low: [f64; 2], high: [f64; 2]) -> Ring {
    vec![
        [low[0], low[1]],
        [high[0], low[1]],
        [high[0], high[1]],
        [low[0], high[1]],
        [low[0], low[1]],
    ]
}

impl Country for Testland {
    fn code(&self) -> &'static str {
        "tl"
    }

    fn name(&self) -> &'static str {
        "Testland"
    }

    fn aliases(&self) -> &'static [&'static str] {
        &["testland"]
    }

    fn time_zone(&self) -> &'static str {
        "UTC"
    }

    fn coordinates(&self) -> &'static str {
        "Testland grid (meters)"
    }

    fn credit(&self) -> &'static str {
        "Testland open data"
    }

    fn locate(&self, _address: &str) -> crate::Result<Place> {
        Ok(Place {
            label: "Testland square".to_string(),
            x: CENTER[0],
            y: CENTER[1],
            latitude: LATITUDE,
            longitude: 4.85,
        })
    }

    fn lidar(&self, area: &Area) -> crate::Result<Vec<LidarPoint>> {
        let steps = |low: f64, high: f64| {
            ((low / SPACING).floor() as i64)..=((high / SPACING).ceil() as i64)
        };
        let mut points = Vec::new();
        for i in steps(area.min_x, area.max_x) {
            for j in steps(area.min_y, area.max_y) {
                let (x, y) = ((i as f64 + 0.5) * SPACING, (j as f64 + 0.5) * SPACING);
                if !area.contains(x, y) {
                    continue;
                }
                let floor = ground(x);
                if let Some(block) = BLOCKS.iter().find(|block| block.covers(x, y)) {
                    points.push(LidarPoint {
                        position: [x, y, floor + block.height],
                        class: 6,
                    });
                    continue;
                }
                points.push(LidarPoint {
                    position: [x, y, floor],
                    class: 2,
                });
                let distance = (x - TREE[0]).hypot(y - TREE[1]);
                if distance < 3.0 {
                    points.push(LidarPoint {
                        position: [x, y, floor + 10.0 - distance],
                        class: 5,
                    });
                }
            }
        }
        Ok(points)
    }

    fn aerial_photo(&self, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        let width = ((area.max_x - area.min_x) / meters_per_pixel).round().max(1.0) as u32;
        let height = ((area.max_y - area.min_y) / meters_per_pixel).round().max(1.0) as u32;
        Ok(RgbImage::from_fn(width, height, |column, row| {
            let x = area.min_x + (column as f64 + 0.5) * meters_per_pixel;
            let y = area.max_y - (row as f64 + 0.5) * meters_per_pixel;
            if BLOCKS.iter().any(|block| block.covers(x, y)) {
                Rgb([170, 90, 70])
            } else if (x - TREE[0]).hypot(y - TREE[1]) < 3.0 {
                Rgb([60, 110, 50])
            } else {
                Rgb([130, 128, 120])
            }
        }))
    }

    fn terrain(&self, area: &Area, cell: f64) -> crate::Result<Grid> {
        let mut terrain = Grid::new(area, cell);
        let centers: Vec<(f64, f64)> = terrain.cell_centers().collect();
        for (x, y) in centers {
            terrain.set(x, y, ground(x));
        }
        Ok(terrain)
    }

    fn buildings(&self, area: &Area) -> crate::Result<Vec<Building>> {
        Ok(BLOCKS
            .iter()
            .filter(|block| overlaps(block.low, block.high, area))
            .map(|block| Building {
                rings: vec![square(block.low, block.high)],
                kind: block.kind,
                floors: Some(block.floors),
                height: Some(block.height),
                ..Building::default()
            })
            .collect())
    }

    fn water(&self, area: &Area) -> crate::Result<Vec<Vec<Ring>>> {
        let (low, high) = POND;
        Ok(if overlaps(low, high, area) {
            vec![vec![square(low, high)]]
        } else {
            Vec::new()
        })
    }

    fn vegetation(&self, _area: &Area) -> crate::Result<Vec<Vegetation>> {
        Ok(Vec::new())
    }

    fn streets(&self, area: &Area) -> crate::Result<Vec<Street>> {
        let (west, east) = ([940.0, 2007.0], [1060.0, 2007.0]);
        Ok(if overlaps(west, east, area) {
            vec![Street {
                name: STREET.to_string(),
                line: vec![west, [1000.0, 2007.0], east],
                width: Some(8.0),
            }]
        } else {
            Vec::new()
        })
    }

    fn sales(&self, area: &Area) -> crate::Result<Vec<Sale>> {
        let home = [990.0, 1992.5];
        Ok(if area.contains(home[0], home[1]) {
            vec![Sale {
                position: home,
                price_per_square_meter: SOLD_AT,
                year: 2024,
            }]
        } else {
            Vec::new()
        })
    }

    fn records(&self, area: &Area) -> crate::Result<Vec<Record>> {
        let home = &BLOCKS[0];
        Ok(if overlaps(home.low, home.high, area) {
            vec![Record {
                outline: vec![square(home.low, home.high)],
                facts: Facts {
                    built: Some(BUILT_IN),
                    energy: Some('D'),
                    ..Facts::default()
                },
            }]
        } else {
            Vec::new()
        })
    }

    fn railways(&self, area: &Area) -> crate::Result<Vec<Railway>> {
        let (south, north) = ([1020.0, 1940.0], [1020.0, 2060.0]);
        Ok(if overlaps(south, north, area) {
            vec![Railway {
                nature: "Tramway".to_string(),
                line: vec![south, north],
            }]
        } else {
            Vec::new()
        })
    }
}
