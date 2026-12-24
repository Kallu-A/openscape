pub fn geocentric(latitude: f64, longitude: f64, a: f64, e2: f64) -> [f64; 3] {
    let sine = latitude.sin();
    let normal = a / (1.0 - e2 * sine * sine).sqrt();
    [
        normal * latitude.cos() * longitude.cos(),
        normal * latitude.cos() * longitude.sin(),
        normal * (1.0 - e2) * sine,
    ]
}

pub fn geographic(x: f64, y: f64, z: f64, a: f64, e2: f64) -> (f64, f64) {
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
