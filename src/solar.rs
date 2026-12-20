use crate::relief::Relief;
use rayon::prelude::*;
use std::f64::consts::PI;

const SOLAR_CONSTANT: f64 = 1361.0;
const SAMPLE_SPACING: usize = 2;
const STEEPEST_ROOF: f64 = 1.73;
const RAY_STEP: f64 = 1.0;
const RAY_STEPS: usize = 400;
const LIFT: f64 = 0.3;
const IDEAL_TILT_DEGREES: f64 = 35.0;
const WELL_PLACED: f64 = 0.8;

#[derive(Clone, Copy)]
pub struct RoofSun {
    pub mean: f64,
    pub best: f64,
    pub well_placed_area: f64,
}

pub struct Sample {
    pub position: [f64; 3],
    pub slope: [f64; 2],
    pub energy: f64,
}

pub struct Solar {
    pub ideal: f64,
    pub samples: Vec<Sample>,
    pub buildings: Vec<Option<RoofSun>>,
}

struct Sun {
    toward: [f64; 3],
    direct: f64,
    diffuse: f64,
    hours: f64,
}

pub fn measure(relief: &Relief, latitude: f64, building_count: usize) -> Solar {
    let suns = year_of_suns(latitude);
    let ideal = ideal_energy(&suns, latitude);
    let surface = &relief.surface;
    let step = surface.cell_size();
    let columns = surface.columns();
    let highest = relief
        .top
        .cell_centers()
        .map(|(x, y)| relief.top.at(x, y))
        .filter(|height| !height.is_nan())
        .fold(f64::NEG_INFINITY, f64::max);
    let spots: Vec<(usize, [f64; 3], [f64; 2])> = surface
        .cell_centers()
        .enumerate()
        .filter(|(index, _)| (index % columns).is_multiple_of(SAMPLE_SPACING) && (index / columns).is_multiple_of(SAMPLE_SPACING))
        .filter_map(|(_, (x, y))| {
            let building = relief.buildings.at(x, y);
            let z = surface.at(x, y);
            if building.is_nan() || z.is_nan() {
                return None;
            }
            let slope = [
                (surface.at(x + step, y) - surface.at(x - step, y)) / (2.0 * step),
                (surface.at(x, y + step) - surface.at(x, y - step)) / (2.0 * step),
            ];
            let steep = slope[0].hypot(slope[1]);
            (steep.is_finite() && steep <= STEEPEST_ROOF).then_some((building as usize, [x, y, z], slope))
        })
        .collect();

    let energies: Vec<f64> = spots
        .par_iter()
        .map(|&(_, position, slope)| {
            let normal = normalized([-slope[0], -slope[1], 1.0]);
            suns.iter()
                .map(|sun| {
                    let facing = dot(normal, sun.toward).max(0.0);
                    let lit = facing > 0.0 && sees(relief, position, sun.toward, highest);
                    let direct = if lit { sun.direct * facing } else { 0.0 };
                    (direct + sun.diffuse * (1.0 + normal[2]) / 2.0) * sun.hours
                })
                .sum::<f64>()
                / 1000.0
        })
        .collect();

    let mut per_building: Vec<Vec<f64>> = vec![Vec::new(); building_count];
    for (&(building, _, _), &energy) in spots.iter().zip(&energies) {
        if let Some(values) = per_building.get_mut(building) {
            values.push(energy);
        }
    }
    let sample_area = (step * SAMPLE_SPACING as f64).powi(2);
    let buildings = per_building
        .into_iter()
        .map(|mut values| {
            if values.is_empty() {
                return None;
            }
            values.sort_by(f64::total_cmp);
            Some(RoofSun {
                mean: values.iter().sum::<f64>() / values.len() as f64,
                best: values[values.len() * 9 / 10],
                well_placed_area: values.iter().filter(|&&value| value >= WELL_PLACED * ideal).count() as f64
                    * sample_area,
            })
        })
        .collect();
    let samples = spots
        .into_iter()
        .zip(energies)
        .map(|((_, position, slope), energy)| Sample {
            position,
            slope,
            energy,
        })
        .collect();
    Solar {
        ideal,
        samples,
        buildings,
    }
}

fn year_of_suns(latitude: f64) -> Vec<Sun> {
    let place = latitude.to_radians();
    let days_in_month = 365.25 / 12.0;
    let mut suns = Vec::new();
    for month in 0..12 {
        let day = 15.0 + month as f64 * days_in_month;
        let declination = (23.44_f64).to_radians() * (2.0 * PI * (284.0 + day) / 365.0).sin();
        for half_hour in 0..48 {
            let hour_angle = ((half_hour as f64 + 0.5) / 2.0 - 12.0) * 15.0_f64.to_radians();
            let rise = place.sin() * declination.sin() + place.cos() * declination.cos() * hour_angle.cos();
            if rise <= 0.02 {
                continue;
            }
            let elevation = rise.asin();
            let azimuth = (-hour_angle.sin()).atan2(declination.tan() * place.cos() - place.sin() * hour_angle.cos());
            let air_mass = 1.0 / rise;
            let direct = SOLAR_CONSTANT * 0.7_f64.powf(air_mass.powf(0.678));
            suns.push(Sun {
                toward: [
                    azimuth.sin() * elevation.cos(),
                    azimuth.cos() * elevation.cos(),
                    rise,
                ],
                direct,
                diffuse: 0.1 * direct * rise,
                hours: 0.5 * days_in_month,
            });
        }
    }
    suns
}

fn ideal_energy(suns: &[Sun], latitude: f64) -> f64 {
    let tilt = IDEAL_TILT_DEGREES.to_radians();
    let toward_equator = if latitude >= 0.0 { -1.0 } else { 1.0 };
    let normal = [0.0, toward_equator * tilt.sin(), tilt.cos()];
    suns.iter()
        .map(|sun| {
            (sun.direct * dot(normal, sun.toward).max(0.0) + sun.diffuse * (1.0 + normal[2]) / 2.0)
                * sun.hours
        })
        .sum::<f64>()
        / 1000.0
}

fn sees(relief: &Relief, [x, y, z]: [f64; 3], toward: [f64; 3], highest: f64) -> bool {
    let across = toward[0].hypot(toward[1]);
    if across < 1e-6 {
        return true;
    }
    let [east, north, rise] = [
        toward[0] / across * RAY_STEP,
        toward[1] / across * RAY_STEP,
        toward[2] / across * RAY_STEP,
    ];
    let (mut x, mut y, mut z) = (x, y, z + LIFT);
    for _ in 0..RAY_STEPS {
        x += east;
        y += north;
        z += rise;
        if z > highest {
            return true;
        }
        let top = relief.top.at(x, y);
        if top.is_nan() {
            return true;
        }
        if top > z {
            return false;
        }
    }
    true
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn normalized([x, y, z]: [f64; 3]) -> [f64; 3] {
    let length = (x * x + y * y + z * z).sqrt();
    [x / length, y / length, z / length]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::Building;
    use crate::scene::{Area, LidarPoint};
    use image::RgbImage;

    fn roofs(height: impl Fn(f64, f64) -> Option<f64>, outlines: Vec<Vec<[f64; 2]>>) -> Relief {
        let area = Area::around(0.0, 0.0, 30.0);
        let points: Vec<LidarPoint> = (0..240)
            .flat_map(|i| (0..240).map(move |j| (i, j)))
            .map(|(i, j)| {
                let x = -30.0 + (i as f64 + 0.5) * 0.25;
                let y = -30.0 + (j as f64 + 0.5) * 0.25;
                match height(x, y) {
                    Some(z) => LidarPoint {
                        position: [x, y, z],
                        class: 6,
                    },
                    None => LidarPoint {
                        position: [x, y, 0.0],
                        class: 2,
                    },
                }
            })
            .collect();
        let buildings: Vec<Building> = outlines
            .into_iter()
            .map(|ring| Building {
                rings: vec![ring],
                ..Building::default()
            })
            .collect();
        Relief::measure(&points, &RgbImage::new(4, 4), &buildings, &area)
    }

    fn square(west: f64, south: f64, east: f64, north: f64) -> Vec<[f64; 2]> {
        vec![[west, south], [east, south], [east, north], [west, north], [west, south]]
    }

    #[test]
    fn a_clear_sky_year_on_a_well_tilted_roof_is_in_the_expected_range() {
        let ideal = ideal_energy(&year_of_suns(45.0), 45.0);

        assert!((1500.0..2600.0).contains(&ideal), "{ideal} kWh/m2");
    }

    #[test]
    fn a_roof_sloping_south_gets_more_sun_than_one_sloping_north() {
        let relief = roofs(
            |x, y| {
                let inside = x.abs() < 6.0 && y.abs() < 6.0;
                inside.then(|| 10.0 + 0.5 * (6.0 - y.abs()))
            },
            vec![square(-6.0, -6.0, 6.0, 6.0)],
        );

        let solar = measure(&relief, 45.0, 1);

        let side = |south: bool| {
            let values: Vec<f64> = solar
                .samples
                .iter()
                .filter(|sample| sample.position[0].abs() < 4.0 && (sample.position[1] < -1.0) == south && sample.position[1].abs() > 1.0 && sample.position[1].abs() < 5.0)
                .map(|sample| sample.energy)
                .collect();
            values.iter().sum::<f64>() / values.len() as f64
        };
        assert!(side(true) > side(false) * 1.2, "south {} north {}", side(true), side(false));
        assert!(solar.buildings[0].is_some());
    }

    #[test]
    fn a_tall_tower_to_the_south_takes_sun_away_from_the_low_roof_behind_it() {
        let relief = roofs(
            |x, y| {
                if x.abs() < 8.0 && (-12.0..-6.0).contains(&y) {
                    Some(40.0)
                } else if x.abs() < 8.0 && (0.0..6.0).contains(&y) {
                    Some(6.0)
                } else if x.abs() < 8.0 && (-28.0..-22.0).contains(&y) {
                    Some(6.0)
                } else {
                    None
                }
            },
            vec![
                square(-8.0, -12.0, 8.0, -6.0),
                square(-8.0, 0.0, 8.0, 6.0),
                square(-8.0, -28.0, 8.0, -22.0),
            ],
        );

        let solar = measure(&relief, 45.0, 3);

        let shaded = solar.buildings[1].unwrap();
        let open = solar.buildings[2].unwrap();
        assert!(shaded.mean < open.mean * 0.9, "shaded {} open {}", shaded.mean, open.mean);
    }
}
