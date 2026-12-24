use crate::geo::area::Area;
use crate::net::http::get;
use image::{ImageFormat, RgbImage, imageops};
use rayon::prelude::*;

const MAX_PHOTO_SIDE: f64 = 12_000.0;

pub fn plain(photo: &RgbImage) -> bool {
    let shades: Vec<u8> = photo
        .pixels()
        .step_by(97)
        .map(|pixel| ((pixel[0] as u16 + pixel[1] as u16 + pixel[2] as u16) / 3) as u8)
        .collect();
    let lowest = shades.iter().copied().min().unwrap_or(0);
    let highest = shades.iter().copied().max().unwrap_or(0);
    highest - lowest < 8
}

pub struct Service {
    pub url: &'static str,
    pub crs: &'static str,
    pub max_side: u32,
    pub north_first: bool,
}

#[derive(Clone, Copy)]
pub struct Piece {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
}

impl Piece {
    pub fn bounds(self, west: f64, north: f64, step: f64) -> [f64; 4] {
        [
            west + self.left as f64 * step,
            north - (self.top + self.height) as f64 * step,
            west + (self.left + self.width) as f64 * step,
            north - self.top as f64 * step,
        ]
    }
}

impl Service {
    pub fn pieces(&self, columns: u32, rows: u32) -> Vec<Piece> {
        let size = |side: u32| side.div_ceil(side.div_ceil(self.max_side).max(1));
        let (width, height) = (size(columns), size(rows));
        (0..rows)
            .step_by(height as usize)
            .flat_map(|top| {
                (0..columns).step_by(width as usize).map(move |left| Piece {
                    left,
                    top,
                    width: width.min(columns - left),
                    height: height.min(rows - top),
                })
            })
            .collect()
    }

    pub fn get_map(
        &self,
        layer: &str,
        format: &str,
        bounds: [f64; 4],
        piece: Piece,
    ) -> crate::Result<Vec<u8>> {
        let [west, south, east, north] = bounds;
        let ordered = if self.north_first { [south, west, north, east] } else { bounds };
        let bbox = ordered.map(|value| value.to_string()).join(",");
        let (width, height) = (piece.width.to_string(), piece.height.to_string());
        get(
            self.url,
            &[
                ("SERVICE", "WMS"),
                ("VERSION", "1.3.0"),
                ("REQUEST", "GetMap"),
                ("LAYERS", layer),
                ("STYLES", ""),
                ("FORMAT", format),
                ("CRS", self.crs),
                ("BBOX", bbox.as_str()),
                ("WIDTH", width.as_str()),
                ("HEIGHT", height.as_str()),
            ],
        )
    }

    pub fn photo(&self, layer: &str, area: &Area, meters_per_pixel: f64) -> crate::Result<RgbImage> {
        self.photo_as(layer, "image/jpeg", area, meters_per_pixel)
    }

    pub fn photo_as(
        &self,
        layer: &str,
        format: &str,
        area: &Area,
        meters_per_pixel: f64,
    ) -> crate::Result<RgbImage> {
        let decoding = ImageFormat::from_mime_type(format).unwrap_or(ImageFormat::Jpeg);
        let pixels = |meters: f64, per_pixel: f64| {
            (meters / per_pixel).round().clamp(1.0, MAX_PHOTO_SIDE) as u32
        };
        let width = pixels(area.max_x - area.min_x, meters_per_pixel);
        let meters_per_pixel = (area.max_x - area.min_x) / width as f64;
        let height = pixels(area.max_y - area.min_y, meters_per_pixel);
        let downloaded: Vec<(Piece, RgbImage)> = self
            .pieces(width, height)
            .into_par_iter()
            .map(|piece| -> crate::Result<(Piece, RgbImage)> {
                let bounds = piece.bounds(area.min_x, area.max_y, meters_per_pixel);
                let bytes = self.get_map(layer, format, bounds, piece)?;
                Ok((
                    piece,
                    image::load_from_memory_with_format(&bytes, decoding)?.to_rgb8(),
                ))
            })
            .collect::<crate::Result<_>>()?;
        let mut photo = RgbImage::new(width, height);
        for (piece, image) in downloaded {
            imageops::replace(&mut photo, &image, piece.left as i64, piece.top as i64);
        }
        Ok(photo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_map_is_asked_in_pieces_the_service_accepts_that_cover_it_exactly_once() {
        let service = Service {
            url: "",
            crs: "",
            max_side: 4000,
            north_first: false,
        };

        let pieces = service.pieces(9000, 3000);

        assert!(
            pieces
                .iter()
                .all(|piece| piece.width <= 4000 && piece.height <= 4000)
        );
        assert_eq!(
            pieces
                .iter()
                .map(|piece| piece.width * piece.height)
                .sum::<u32>(),
            9000 * 3000
        );
        assert_eq!(pieces.len(), 3);
    }
}
