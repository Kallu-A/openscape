use crate::geo::area::Area;
use image::RgbImage;

pub fn photo_color(photo: &RgbImage, area: &Area, x: f64, y: f64) -> [u8; 3] {
    let last_column = (photo.width() - 1) as f64;
    let last_row = (photo.height() - 1) as f64;
    let column = ((x - area.min_x) / (area.max_x - area.min_x) * photo.width() as f64)
        .clamp(0.0, last_column);
    let row =
        ((area.max_y - y) / (area.max_y - area.min_y) * photo.height() as f64).clamp(0.0, last_row);
    photo.get_pixel(column as u32, row as u32).0
}

pub fn snow(photo: &RgbImage) -> RgbImage {
    let snow = [236.0, 240.0, 246.0];
    let mut snowed = photo.clone();
    for pixel in snowed.pixels_mut() {
        pixel.0 = [0, 1, 2].map(|k| (pixel.0[k] as f64 * 0.32 + snow[k] * 0.68).round() as u8);
    }
    snowed
}

pub fn lift_shadows(photo: &RgbImage) -> RgbImage {
    let mut lifted = photo.clone();
    for pixel in lifted.pixels_mut() {
        let [red, green, blue] = pixel.0.map(|channel| channel as f64 / 255.0);
        let luminance = 0.299 * red + 0.587 * green + 0.114 * blue;
        let lift = 0.25 * (1.0 - luminance).powi(4);
        pixel.0 = [red, green, blue].map(|channel| {
            let lifted = luminance + lift + (channel - luminance) * (1.0 - 2.0 * lift);
            (lifted * 255.0).round().clamp(0.0, 255.0) as u8
        });
    }
    lifted
}

pub fn sunlight(facing: Option<[f64; 2]>) -> f64 {
    facing.map_or(0.9, |[east, north]| {
        0.8 + 0.4 * (-(east + north) * 0.71).max(0.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn under_snow_a_dark_street_turns_nearly_white_but_keeps_a_trace_of_its_shade() {
        let mut photo = RgbImage::new(2, 1);
        photo.put_pixel(0, 0, Rgb([40, 40, 40]));
        photo.put_pixel(1, 0, Rgb([200, 120, 90]));

        let snowed = snow(&photo);

        let [street, roof] = [snowed.get_pixel(0, 0).0, snowed.get_pixel(1, 0).0];
        assert!(street[0] > 160);
        assert!(roof[0] > street[0]);
    }

    #[test]
    fn a_bluish_shadow_gets_lighter_without_turning_bluer_while_a_sunny_roof_keeps_its_color() {
        let mut photo = RgbImage::new(2, 1);
        photo.put_pixel(0, 0, Rgb([30, 30, 40]));
        photo.put_pixel(1, 0, Rgb([200, 120, 90]));

        let lifted = lift_shadows(&photo);

        let shadow = lifted.get_pixel(0, 0).0;
        assert!(shadow[0] > 50 && shadow[2] > shadow[0] && shadow[2] - shadow[0] <= 10);
        let roof = lifted.get_pixel(1, 0).0;
        assert!(
            roof.iter()
                .zip([200, 120, 90])
                .all(|(&lifted, original)| lifted.abs_diff(original) <= 5)
        );
    }
}
