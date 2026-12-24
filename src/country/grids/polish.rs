const SEMI_MAJOR_AXIS: f64 = 6_378_137.0;
const FLATTENING: f64 = 1.0 / 298.257_222_101;
const CENTRAL_MERIDIAN: f64 = 19.0;
const SCALE: f64 = 0.9993;
const FALSE_EAST: f64 = 500_000.0;
const FALSE_NORTH: f64 = -5_300_000.0;

struct Series {
    radius: f64,
    forward: [f64; 3],
    backward: [f64; 3],
    latitude: [f64; 3],
    eccentricity_term: f64,
}

fn series() -> Series {
    let n = FLATTENING / (2.0 - FLATTENING);
    let (n2, n3) = (n * n, n * n * n);
    Series {
        radius: SEMI_MAJOR_AXIS / (1.0 + n) * (1.0 + n2 / 4.0 + n2 * n2 / 64.0),
        forward: [n / 2.0 - 2.0 * n2 / 3.0 + 5.0 * n3 / 16.0, 13.0 * n2 / 48.0 - 3.0 * n3 / 5.0, 61.0 * n3 / 240.0],
        backward: [n / 2.0 - 2.0 * n2 / 3.0 + 37.0 * n3 / 96.0, n2 / 48.0 + n3 / 15.0, 17.0 * n3 / 480.0],
        latitude: [2.0 * n - 2.0 * n2 / 3.0 - 2.0 * n3, 7.0 * n2 / 3.0 - 8.0 * n3 / 5.0, 56.0 * n3 / 15.0],
        eccentricity_term: 2.0 * n.sqrt() / (1.0 + n),
    }
}

pub fn to_puwg92(latitude: f64, longitude: f64) -> [f64; 2] {
    let s = series();
    let (phi, lambda) = (latitude.to_radians(), (longitude - CENTRAL_MERIDIAN).to_radians());
    let t = (phi.sin().atanh() - s.eccentricity_term * (s.eccentricity_term * phi.sin()).atanh()).sinh();
    let (xi0, eta0) = ((t / lambda.cos()).atan(), (lambda.sin() / (1.0 + t * t).sqrt()).atanh());
    let (mut xi, mut eta) = (xi0, eta0);
    for (j, alpha) in s.forward.iter().enumerate() {
        let k = 2.0 * (j + 1) as f64;
        xi += alpha * (k * xi0).sin() * (k * eta0).cosh();
        eta += alpha * (k * xi0).cos() * (k * eta0).sinh();
    }
    [FALSE_EAST + SCALE * s.radius * eta, FALSE_NORTH + SCALE * s.radius * xi]
}

pub fn to_wgs84(east: f64, north: f64) -> [f64; 2] {
    let s = series();
    let (xi, eta) = ((north - FALSE_NORTH) / (SCALE * s.radius), (east - FALSE_EAST) / (SCALE * s.radius));
    let (mut xi0, mut eta0) = (xi, eta);
    for (j, beta) in s.backward.iter().enumerate() {
        let k = 2.0 * (j + 1) as f64;
        xi0 -= beta * (k * xi).sin() * (k * eta).cosh();
        eta0 -= beta * (k * xi).cos() * (k * eta).sinh();
    }
    let chi = (xi0.sin() / eta0.cosh()).asin();
    let mut phi = chi;
    for (j, delta) in s.latitude.iter().enumerate() {
        phi += delta * (2.0 * (j + 1) as f64 * chi).sin();
    }
    [phi.to_degrees(), CENTRAL_MERIDIAN + (eta0.sinh() / xi0.cos()).atan().to_degrees()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gps_positions_land_within_a_meter_of_the_polish_geocoder_own_puwg92() {
        let (latitude, longitude) = (50.062_725_846_615_9, 19.939_620_249_151_5);

        let [east, north] = to_puwg92(latitude, longitude);
        let [back_latitude, back_longitude] = to_wgs84(east, north);

        assert!((east - 567_231.47).abs() < 1.0 && (north - 244_363.25).abs() < 1.0, "gave {east}, {north}");
        assert!((back_latitude - latitude).abs() < 1e-7 && (back_longitude - longitude).abs() < 1e-7);
    }
}
