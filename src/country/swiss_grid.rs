use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

const BESSEL_A: f64 = 6_377_397.155;
const BESSEL_E2: f64 = 0.006_674_372_230_614;
const WGS84_A: f64 = 6_378_137.0;
const WGS84_E2: f64 = 0.006_694_379_990_197;
const SHIFT: [f64; 3] = [674.374, 15.056, 405.346];
const LONGITUDE_0: f64 = 7.439_583_333_333_333;
const SPHERE: f64 = 6_378_815.903_65;
const ALPHA: f64 = 1.000_729_138_430_38;
const B_0: f64 = 46.907_731_457_898;
const K: f64 = 0.003_066_732_377_275_1;
const EAST_0: f64 = 2_600_000.0;
const NORTH_0: f64 = 1_200_000.0;

pub fn to_lv95(latitude: f64, longitude: f64) -> [f64; 2] {
    let [x, y, z] = geocentric(latitude.to_radians(), longitude.to_radians(), WGS84_A, WGS84_E2);
    let (latitude, longitude) =
        geographic(x - SHIFT[0], y - SHIFT[1], z - SHIFT[2], BESSEL_A, BESSEL_E2);
    let e = BESSEL_E2.sqrt();
    let sine = latitude.sin();
    let s = ALPHA * (FRAC_PI_4 + latitude / 2.0).tan().ln()
        - ALPHA * e / 2.0 * ((1.0 + e * sine) / (1.0 - e * sine)).ln()
        + K;
    let b = 2.0 * (s.exp().atan() - FRAC_PI_4);
    let l = ALPHA * (longitude - LONGITUDE_0.to_radians());
    let b_0 = B_0.to_radians();
    let l_bar = (l.sin() / (b_0.sin() * b.tan() + b_0.cos() * l.cos())).atan();
    let b_bar = (b_0.cos() * b.sin() - b_0.sin() * b.cos() * l.cos()).asin();
    [
        EAST_0 + SPHERE * l_bar,
        NORTH_0 + SPHERE / 2.0 * ((1.0 + b_bar.sin()) / (1.0 - b_bar.sin())).ln(),
    ]
}

pub fn to_wgs84(east: f64, north: f64) -> [f64; 2] {
    let l_bar = (east - EAST_0) / SPHERE;
    let b_bar = 2.0 * (((north - NORTH_0) / SPHERE).exp().atan() - FRAC_PI_4);
    let b_0 = B_0.to_radians();
    let b = (b_0.cos() * b_bar.sin() + b_0.sin() * b_bar.cos() * l_bar.cos()).asin();
    let l = (l_bar.sin() / (b_0.cos() * l_bar.cos() - b_0.sin() * b_bar.tan())).atan();
    let longitude = LONGITUDE_0.to_radians() + l / ALPHA;
    let e = BESSEL_E2.sqrt();
    let mut latitude = b;
    for _ in 0..8 {
        let s = ((FRAC_PI_4 + b / 2.0).tan().ln() - K) / ALPHA
            + e * (FRAC_PI_4 + (e * latitude.sin()).asin() / 2.0).tan().ln();
        latitude = 2.0 * s.exp().atan() - FRAC_PI_2;
    }
    let [x, y, z] = geocentric(latitude, longitude, BESSEL_A, BESSEL_E2);
    let (latitude, longitude) =
        geographic(x + SHIFT[0], y + SHIFT[1], z + SHIFT[2], WGS84_A, WGS84_E2);
    [latitude.to_degrees(), longitude.to_degrees()]
}

pub(super) fn geocentric(latitude: f64, longitude: f64, a: f64, e2: f64) -> [f64; 3] {
    let sine = latitude.sin();
    let normal = a / (1.0 - e2 * sine * sine).sqrt();
    [
        normal * latitude.cos() * longitude.cos(),
        normal * latitude.cos() * longitude.sin(),
        normal * (1.0 - e2) * sine,
    ]
}

pub(super) fn geographic(x: f64, y: f64, z: f64, a: f64, e2: f64) -> (f64, f64) {
    let longitude = y.atan2(x);
    let across = x.hypot(y);
    let mut latitude = z.atan2(across * (1.0 - e2));
    for _ in 0..6 {
        let sine = latitude.sin();
        let normal = a / (1.0 - e2 * sine * sine).sqrt();
        let height = across / latitude.cos() - normal;
        latitude = z.atan2(across * (1.0 - e2 * normal / (normal + height)));
    }
    (latitude, longitude)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gps_positions_land_within_a_few_centimeters_of_swisstopo_own_conversion() {
        let places = [
            ((46.946_773_529_052_734, 7.444_191_932_678_223), [2_600_423.246, 1_199_520.938]),
            ((46.2044, 6.1432), [2_500_016.011, 1_117_821.059]),
            ((47.3769, 8.5417), [2_683_303.887, 1_247_925.616]),
        ];

        for ((latitude, longitude), official) in places {
            let [east, north] = to_lv95(latitude, longitude);
            assert!(
                (east - official[0]).abs() < 0.05 && (north - official[1]).abs() < 0.05,
                "{latitude}, {longitude} gave {east}, {north} instead of {official:?}"
            );
            let [back_latitude, back_longitude] = to_wgs84(east, north);
            assert!((back_latitude - latitude).abs() < 1e-7 && (back_longitude - longitude).abs() < 1e-7);
        }
    }
}
