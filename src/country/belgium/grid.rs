use crate::country::shared::datum::{geocentric, geographic};
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

const HAYFORD_A: f64 = 6_378_388.0;
const HAYFORD_E2: f64 = 0.006_722_670_022_333_32;
const WGS84_A: f64 = 6_378_137.0;
const WGS84_E2: f64 = 0.006_694_379_990_197;
const SHIFT: [f64; 3] = [-106.8686, 52.2978, -103.7239];
const ROTATION_SECONDS: [f64; 3] = [-0.3366, 0.457, -1.8422];
const SCALE_PPM: f64 = -1.2747;
const LONGITUDE_0: f64 = 4.367_486_666_666_667;
const LATITUDE_1: f64 = 51.166_667_233_333_33;
const LATITUDE_2: f64 = 49.833_333_9;
const EAST_0: f64 = 150_000.013;
const NORTH_0: f64 = 5_400_088.438;

pub fn to_lambert72(latitude: f64, longitude: f64) -> [f64; 2] {
    let wgs84 = geocentric(latitude.to_radians(), longitude.to_radians(), WGS84_A, WGS84_E2);
    let [x, y, z] = helmert(wgs84, -1.0);
    let (latitude, longitude) = geographic(x, y, z, HAYFORD_A, HAYFORD_E2);
    let (n, f) = cone();
    let r = HAYFORD_A * f * stretch(latitude).powf(n);
    let theta = n * (longitude - LONGITUDE_0.to_radians());
    [EAST_0 + r * theta.sin(), NORTH_0 - r * theta.cos()]
}

pub fn to_wgs84(east: f64, north: f64) -> [f64; 2] {
    let (n, f) = cone();
    let (dx, dy) = (east - EAST_0, -(north - NORTH_0));
    let r = dx.hypot(dy).copysign(n);
    let t = (r / (HAYFORD_A * f)).powf(1.0 / n);
    let longitude = dx.atan2(dy) / n + LONGITUDE_0.to_radians();
    let e = HAYFORD_E2.sqrt();
    let mut latitude = FRAC_PI_2 - 2.0 * t.atan();
    for _ in 0..8 {
        let sine = latitude.sin();
        latitude = FRAC_PI_2 - 2.0 * (t * ((1.0 - e * sine) / (1.0 + e * sine)).powf(e / 2.0)).atan();
    }
    let hayford = geocentric(latitude, longitude, HAYFORD_A, HAYFORD_E2);
    let [x, y, z] = helmert(hayford, 1.0);
    let (latitude, longitude) = geographic(x, y, z, WGS84_A, WGS84_E2);
    [latitude.to_degrees(), longitude.to_degrees()]
}

fn cone() -> (f64, f64) {
    let (first, second) = (LATITUDE_1.to_radians(), LATITUDE_2.to_radians());
    let m = |latitude: f64| latitude.cos() / (1.0 - HAYFORD_E2 * latitude.sin().powi(2)).sqrt();
    let n = (m(first).ln() - m(second).ln()) / (stretch(first).ln() - stretch(second).ln());
    (n, m(first) / (n * stretch(first).powf(n)))
}

fn stretch(latitude: f64) -> f64 {
    let e = HAYFORD_E2.sqrt();
    let sine = latitude.sin();
    (FRAC_PI_4 - latitude / 2.0).tan() / ((1.0 - e * sine) / (1.0 + e * sine)).powf(e / 2.0)
}

fn helmert([x, y, z]: [f64; 3], direction: f64) -> [f64; 3] {
    let [rx, ry, rz] = ROTATION_SECONDS.map(|seconds| direction * (seconds / 3600.0).to_radians());
    let scale = 1.0 + direction * SCALE_PPM * 1e-6;
    let [tx, ty, tz] = SHIFT.map(|shift| direction * shift);
    [
        tx + scale * (x + rz * y - ry * z),
        ty + scale * (-rz * x + y + rx * z),
        tz + scale * (ry * x - rx * y + z),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gps_positions_land_within_a_meter_of_the_flemish_geocoder_own_lambert_72() {
        let places = [
            ((51.218_599_900_145_96, 4.405_268_972_389_208), [152_550.99, 212_073.06]),
            ((51.054_580_432_988_91, 3.722_311_888_759_801), [104_675.59, 194_021.93]),
        ];

        for ((latitude, longitude), official) in places {
            let [east, north] = to_lambert72(latitude, longitude);
            assert!(
                (east - official[0]).abs() < 1.0 && (north - official[1]).abs() < 1.0,
                "{latitude}, {longitude} gave {east}, {north} instead of {official:?}"
            );
            let [back_latitude, back_longitude] = to_wgs84(east, north);
            assert!((back_latitude - latitude).abs() < 1e-6 && (back_longitude - longitude).abs() < 1e-6);
        }
    }
}
