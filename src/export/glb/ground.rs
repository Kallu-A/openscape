use super::{MAX_TEXTURE, TEXTURE_MARGIN};
use crate::mesh::Mesh;
use image::{RgbImage, imageops};
use std::collections::HashMap;

pub struct GroundPart {
    pub photo: RgbImage,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

pub fn ground_parts(mesh: &Mesh, photo: &RgbImage) -> Vec<GroundPart> {
    let (width, height) = photo.dimensions();
    let inner = MAX_TEXTURE - 2 * TEXTURE_MARGIN;
    let count = |side: u32| {
        if side <= MAX_TEXTURE {
            1
        } else {
            side.div_ceil(inner)
        }
    };
    let (across, down) = (count(width), count(height));
    let tile = |position: f32, side: u32, tiles: u32| {
        ((position as f64 * side as f64) / inner as f64)
            .floor()
            .clamp(0.0, (tiles - 1) as f64) as usize
    };

    let mut groups: Vec<Vec<[u32; 3]>> = vec![Vec::new(); (across * down) as usize];
    for triangle in &mesh.ground_triangles {
        let center = [0, 1].map(|k| {
            triangle
                .iter()
                .map(|&index| mesh.ground_uvs[index as usize][k])
                .sum::<f32>()
                / 3.0
        });
        groups[tile(center[1], height, down) * across as usize + tile(center[0], width, across)]
            .push(*triangle);
    }

    groups
        .into_iter()
        .filter(|triangles| !triangles.is_empty())
        .map(|triangles| {
            let mut renumbered: HashMap<u32, u32> = HashMap::new();
            let mut part = GroundPart {
                photo: RgbImage::new(1, 1),
                positions: Vec::new(),
                uvs: Vec::new(),
                colors: Vec::new(),
                triangles: Vec::new(),
            };
            let mut pixels = Vec::new();
            for triangle in triangles {
                let corners = triangle.map(|vertex| {
                    *renumbered.entry(vertex).or_insert_with(|| {
                        let [u, v] = mesh.ground_uvs[vertex as usize];
                        part.positions.push(mesh.ground_positions[vertex as usize]);
                        part.colors.push(mesh.ground_colors[vertex as usize]);
                        pixels.push([u as f64 * width as f64, v as f64 * height as f64]);
                        part.positions.len() as u32 - 1
                    })
                });
                part.triangles.push(corners);
            }
            let low = pixels.iter().fold([f64::INFINITY; 2], |low, p| {
                [low[0].min(p[0]), low[1].min(p[1])]
            });
            let high = pixels.iter().fold([f64::NEG_INFINITY; 2], |high, p| {
                [high[0].max(p[0]), high[1].max(p[1])]
            });
            let left = (low[0].floor().max(0.0) as u32).min(width - 1);
            let top = (low[1].floor().max(0.0) as u32).min(height - 1);
            let right = (high[0].ceil().max(0.0) as u32)
                .clamp(left + 1, width)
                .min(left + MAX_TEXTURE);
            let bottom = (high[1].ceil().max(0.0) as u32)
                .clamp(top + 1, height)
                .min(top + MAX_TEXTURE);
            part.photo =
                imageops::crop_imm(photo, left, top, right - left, bottom - top).to_image();
            part.uvs = pixels
                .iter()
                .map(|&[x, y]| {
                    [
                        ((x - left as f64) / (right - left) as f64) as f32,
                        ((y - top as f64) / (bottom - top) as f64) as f32,
                    ]
                })
                .collect();
            part
        })
        .collect()
}
