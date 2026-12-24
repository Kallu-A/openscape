const LATITUDE_0: f64 = 52.155_174_40;
const LONGITUDE_0: f64 = 5.387_206_21;
const EAST_0: f64 = 155_000.0;
const NORTH_0: f64 = 463_000.0;

const TO_EAST: [(i32, i32, f64); 9] = [
    (0, 1, 190_094.945),
    (1, 1, -11_832.228),
    (2, 1, -114.221),
    (0, 3, -32.391),
    (1, 0, -0.705),
    (3, 1, -2.340),
    (1, 3, -0.608),
    (0, 2, -0.008),
    (2, 3, 0.148),
];
const TO_NORTH: [(i32, i32, f64); 10] = [
    (1, 0, 309_056.544),
    (0, 2, 3_638.893),
    (2, 0, 73.077),
    (1, 2, -157.984),
    (3, 0, 59.788),
    (0, 1, 0.433),
    (2, 2, -6.439),
    (1, 1, -0.032),
    (0, 4, 0.092),
    (1, 4, -0.054),
];
const TO_LATITUDE: [(i32, i32, f64); 11] = [
    (0, 1, 3_235.653_89),
    (2, 0, -32.582_97),
    (0, 2, -0.247_50),
    (2, 1, -0.849_78),
    (0, 3, -0.065_50),
    (2, 2, -0.017_09),
    (1, 0, -0.007_38),
    (4, 0, 0.005_30),
    (2, 3, -0.000_39),
    (4, 1, 0.000_33),
    (1, 1, -0.000_12),
];
const TO_LONGITUDE: [(i32, i32, f64); 12] = [
    (1, 0, 5_260.529_16),
    (1, 1, 105.946_84),
    (1, 2, 2.456_56),
    (3, 0, -0.818_85),
    (1, 3, 0.055_94),
    (3, 1, -0.056_07),
    (0, 1, 0.011_99),
    (3, 2, -0.002_56),
    (1, 4, 0.001_28),
    (0, 2, 0.000_22),
    (2, 0, -0.000_22),
    (5, 0, 0.000_26),
];

pub fn to_rd(latitude: f64, longitude: f64) -> [f64; 2] {
    let (north, east) = (0.36 * (latitude - LATITUDE_0), 0.36 * (longitude - LONGITUDE_0));
    [
        EAST_0 + series(&TO_EAST, north, east),
        NORTH_0 + series(&TO_NORTH, north, east),
    ]
}

pub fn to_wgs84(east: f64, north: f64) -> [f64; 2] {
    let (across, up) = ((east - EAST_0) * 1e-5, (north - NORTH_0) * 1e-5);
    [
        LATITUDE_0 + series(&TO_LATITUDE, across, up) / 3600.0,
        LONGITUDE_0 + series(&TO_LONGITUDE, across, up) / 3600.0,
    ]
}

fn series(terms: &[(i32, i32, f64)], first: f64, second: f64) -> f64 {
    terms.iter().map(|&(p, q, factor)| factor * first.powi(p) * second.powi(q)).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gps_positions_land_within_a_meter_of_the_dutch_geocoder_own_rd() {
        let (latitude, longitude) = (52.372_970_89, 4.893_044_33);

        let [east, north] = to_rd(latitude, longitude);
        let [back_latitude, back_longitude] = to_wgs84(east, north);

        assert!((east - 121_347.914).abs() < 1.0 && (north - 487_347.519).abs() < 1.0, "gave {east}, {north}");
        assert!((back_latitude - latitude).abs() < 1e-5 && (back_longitude - longitude).abs() < 1e-5);
    }
}
