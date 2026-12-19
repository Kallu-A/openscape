pub type Ring = Vec<[f64; 2]>;

pub fn bounds(rings: &[Ring]) -> ([f64; 2], [f64; 2]) {
    rings.iter().flatten().fold(
        ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
        |(low, high), point| {
            (
                [low[0].min(point[0]), low[1].min(point[1])],
                [high[0].max(point[0]), high[1].max(point[1])],
            )
        },
    )
}

pub fn encloses(rings: &[Ring], x: f64, y: f64) -> bool {
    let mut inside = false;
    for ring in rings {
        for (a, b) in ring.iter().zip(ring.iter().skip(1)) {
            if (a[1] > y) != (b[1] > y) && x < a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                inside = !inside;
            }
        }
    }
    inside
}

pub fn noise(x: f64, y: f64, salt: f64) -> f64 {
    ((x * 12.9898 + y * 78.233 + salt).sin() * 43_758.545_3)
        .fract()
        .abs()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_in_a_courtyard_is_outside_the_building_around_it() {
        let outer = vec![
            [0.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [0.0, 0.0],
        ];
        let courtyard = vec![[4.0, 4.0], [6.0, 4.0], [6.0, 6.0], [4.0, 6.0], [4.0, 4.0]];
        let building = [outer, courtyard];

        assert!(encloses(&building, 2.0, 2.0));
        assert!(!encloses(&building, 5.0, 5.0));
        assert_eq!(bounds(&building), ([0.0, 0.0], [10.0, 10.0]));
    }

    #[test]
    fn the_same_place_always_draws_the_same_chance_between_zero_and_one() {
        assert_eq!(noise(3.0, 4.0, 1.0), noise(3.0, 4.0, 1.0));
        assert!((0.0..1.0).contains(&noise(-120.5, 33.25, 2.0)));
    }
}
