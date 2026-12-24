pub fn to_lambert93(latitude: f64, longitude: f64) -> [f64; 2] {
    let e = 0.081_819_191_042_815_8;
    let n = 0.725_607_765_053_267;
    let c = 11_754_255.426_096;
    let phi = latitude.to_radians();
    let isometric = ((std::f64::consts::FRAC_PI_4 + phi / 2.0).tan()
        * ((1.0 - e * phi.sin()) / (1.0 + e * phi.sin())).powf(e / 2.0))
    .ln();
    let radius = c * (-n * isometric).exp();
    let gamma = n * (longitude - 3.0).to_radians();
    [
        700_000.0 + radius * gamma.sin(),
        12_655_612.049_876 - radius * gamma.cos(),
    ]
}
