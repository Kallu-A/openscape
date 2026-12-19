use crate::facades;
use crate::mesh::Mesh;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage, imageops};
use rayon::prelude::*;
use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

const MAX_TEXTURE: u32 = 4096;
const TEXTURE_MARGIN: u32 = 256;

pub fn write(path: &Path, mesh: &Mesh, photo: &RgbImage) -> io::Result<()> {
    fs::write(path, glb_bytes(mesh, photo).map_err(io::Error::other)?)
}

struct Surface<'a> {
    positions: &'a [[f32; 3]],
    triangles: &'a [[u32; 3]],
    uvs: Option<&'a [[f32; 2]]>,
    colors: Option<&'a [[f32; 3]]>,
    material: usize,
}

struct GroundPart {
    photo: RgbImage,
    positions: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 3]>,
    triangles: Vec<[u32; 3]>,
}

fn ground_parts(mesh: &Mesh, photo: &RgbImage) -> Vec<GroundPart> {
    let (width, height) = photo.dimensions();
    let inner = MAX_TEXTURE - 2 * TEXTURE_MARGIN;
    let count = |side: u32| if side <= MAX_TEXTURE { 1 } else { side.div_ceil(inner) };
    let (across, down) = (count(width), count(height));
    let span = |index: u32, tiles: u32, side: u32| {
        if tiles == 1 {
            (0, side)
        } else {
            ((index * inner).saturating_sub(TEXTURE_MARGIN), ((index + 1) * inner + TEXTURE_MARGIN).min(side))
        }
    };

    let mut parts: Vec<GroundPart> = Vec::new();
    let mut crops = Vec::new();
    for row in 0..down {
        for column in 0..across {
            let (left, right) = span(column, across, width);
            let (top, bottom) = span(row, down, height);
            crops.push([left, top, right, bottom]);
            parts.push(GroundPart {
                photo: imageops::crop_imm(photo, left, top, right - left, bottom - top).to_image(),
                positions: Vec::new(),
                uvs: Vec::new(),
                colors: Vec::new(),
                triangles: Vec::new(),
            });
        }
    }

    let mut renumbered = vec![vec![u32::MAX; mesh.ground_positions.len()]; parts.len()];
    for triangle in &mesh.ground_triangles {
        let center = [0, 1].map(|k| triangle.iter().map(|&index| mesh.ground_uvs[index as usize][k]).sum::<f32>() / 3.0);
        let tile = |position: f32, side: u32, tiles: u32| {
            ((position as f64 * side as f64) / inner as f64).floor().clamp(0.0, (tiles - 1) as f64) as u32
        };
        let index = (tile(center[1], height, down) * across + tile(center[0], width, across)) as usize;
        let [left, top, right, bottom] = crops[index];
        let part = &mut parts[index];
        let numbers = &mut renumbered[index];
        let corners = triangle.map(|vertex| {
            let vertex = vertex as usize;
            if numbers[vertex] == u32::MAX {
                numbers[vertex] = part.positions.len() as u32;
                let [u, v] = mesh.ground_uvs[vertex];
                part.positions.push(mesh.ground_positions[vertex]);
                part.colors.push(mesh.ground_colors[vertex]);
                part.uvs.push([
                    ((u as f64 * width as f64 - left as f64) / (right - left) as f64) as f32,
                    ((v as f64 * height as f64 - top as f64) / (bottom - top) as f64) as f32,
                ]);
            }
            numbers[vertex]
        });
        part.triangles.push(corners);
    }
    parts
}

fn linear_light(shade: f32) -> f32 {
    let shade = shade.clamp(0.0, 1.0);
    if shade <= 0.04045 { shade / 12.92 } else { ((shade + 0.055) / 1.055).powf(2.4) }
}

fn glb_bytes(mesh: &Mesh, photo: &RgbImage) -> Result<Vec<u8>, image::ImageError> {
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();
    let mut primitives = Vec::new();

    let mut add_view = |bin: &mut Vec<u8>, bytes: &[u8], target: Option<u32>, stride: Option<usize>| -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(bytes);
        let target = target.map_or(String::new(), |target| format!(r#","target":{target}"#));
        let stride = stride.map_or(String::new(), |stride| format!(r#","byteStride":{stride}"#));
        buffer_views.push(format!(
            r#"{{"buffer":0,"byteOffset":{offset},"byteLength":{}{target}{stride}}}"#,
            bytes.len()
        ));
        buffer_views.len() - 1
    };
    let mut add_accessor = |accessor: String| -> usize {
        accessors.push(accessor);
        accessors.len() - 1
    };
    let unlit = r#""doubleSided":true,"extensions":{"KHR_materials_unlit":{}}"#;

    let parts = ground_parts(mesh, photo);
    let jpegs: Vec<Result<Vec<u8>, image::ImageError>> = parts
        .par_iter()
        .map(|part| {
            let mut jpeg = Vec::new();
            JpegEncoder::new_with_quality(&mut jpeg, 90).encode_image(&part.photo)?;
            Ok(jpeg)
        })
        .collect();
    let pngs: Vec<Result<Vec<u8>, image::ImageError>> = mesh
        .facades
        .par_iter()
        .map(|facade| {
            let mut png = Vec::new();
            facades::texture(facade.look, mesh.night).write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
            Ok(png)
        })
        .collect();

    let mut images = Vec::new();
    let mut textures = Vec::new();
    let mut materials = Vec::new();
    let mut surfaces = Vec::new();
    for (part, jpeg) in parts.iter().zip(jpegs) {
        let view = add_view(&mut bin, &jpeg?, None, None);
        images.push(format!(r#"{{"bufferView":{view},"mimeType":"image/jpeg"}}"#));
        textures.push(format!(r#"{{"source":{},"sampler":0}}"#, images.len() - 1));
        materials.push(format!(
            r#"{{"name":"aerial photo","pbrMetallicRoughness":{{"baseColorTexture":{{"index":{}}},"metallicFactor":0,"roughnessFactor":1}},{unlit}}}"#,
            textures.len() - 1
        ));
        surfaces.push(Surface {
            positions: &part.positions,
            triangles: &part.triangles,
            uvs: Some(&part.uvs),
            colors: Some(&part.colors),
            material: materials.len() - 1,
        });
    }
    materials.push(format!(r#"{{"name":"painted","pbrMetallicRoughness":{{"metallicFactor":0,"roughnessFactor":1}},{unlit}}}"#));
    surfaces.push(Surface {
        positions: &mesh.painted_positions,
        triangles: &mesh.painted_triangles,
        uvs: None,
        colors: Some(&mesh.painted_colors),
        material: materials.len() - 1,
    });
    for (facade, png) in mesh.facades.iter().zip(pngs) {
        let view = add_view(&mut bin, &png?, None, None);
        images.push(format!(r#"{{"bufferView":{view},"mimeType":"image/png"}}"#));
        textures.push(format!(r#"{{"source":{},"sampler":1}}"#, images.len() - 1));
        materials.push(format!(
            r#"{{"name":"{:?} {:?} facade","pbrMetallicRoughness":{{"baseColorTexture":{{"index":{}}},"metallicFactor":0,"roughnessFactor":1}},{unlit}}}"#,
            facade.look.material,
            facade.look.openings,
            textures.len() - 1
        ));
        surfaces.push(Surface {
            positions: &facade.positions,
            triangles: &facade.triangles,
            uvs: Some(&facade.uvs),
            colors: Some(&facade.colors),
            material: materials.len() - 1,
        });
    }

    let up_y = |[east, north, up]: [f32; 3]| [east, up, -north];
    let extent = surfaces
        .iter()
        .flat_map(|surface| surface.positions.iter())
        .flat_map(|&position| up_y(position))
        .fold(0.0_f32, |extent, value| extent.max(value.abs()));
    let scale = (extent / 32_000.0).max(1e-6);

    for surface in surfaces {
        if surface.positions.is_empty() || surface.triangles.is_empty() {
            continue;
        }
        let quantized: Vec<[i16; 3]> = surface
            .positions
            .iter()
            .map(|&position| up_y(position).map(|value| (value / scale).round() as i16))
            .collect();
        let (min, max) = quantized.iter().fold(([i16::MAX; 3], [i16::MIN; 3]), |(min, max), p| {
            ([0, 1, 2].map(|k| min[k].min(p[k])), [0, 1, 2].map(|k| max[k].max(p[k])))
        });
        let vertex_count = quantized.len();
        let position_bytes: Vec<u8> = quantized
            .iter()
            .flat_map(|position| position.iter().flat_map(|value| value.to_le_bytes()).chain([0, 0]))
            .collect();
        let position_view = add_view(&mut bin, &position_bytes, Some(34962), Some(8));
        let mut attributes = vec![format!(
            r#""POSITION":{}"#,
            add_accessor(format!(
                r#"{{"bufferView":{position_view},"componentType":5122,"count":{vertex_count},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
                min[0], min[1], min[2], max[0], max[1], max[2]
            ))
        )];
        if let Some(uvs) = surface.uvs {
            let bytes: Vec<u8> = uvs.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
            let view = add_view(&mut bin, &bytes, Some(34962), None);
            attributes.push(format!(
                r#""TEXCOORD_0":{}"#,
                add_accessor(format!(r#"{{"bufferView":{view},"componentType":5126,"count":{vertex_count},"type":"VEC2"}}"#))
            ));
        }
        if let Some(colors) = surface.colors {
            let bytes: Vec<u8> = colors
                .iter()
                .flat_map(|color| color.map(|channel| (linear_light(channel) * 255.0).round() as u8).into_iter().chain([0]))
                .collect();
            let view = add_view(&mut bin, &bytes, Some(34962), Some(4));
            attributes.push(format!(
                r#""COLOR_0":{}"#,
                add_accessor(format!(
                    r#"{{"bufferView":{view},"componentType":5121,"normalized":true,"count":{vertex_count},"type":"VEC3"}}"#
                ))
            ));
        }
        let index_bytes: Vec<u8> = surface.triangles.iter().flatten().flat_map(|index| index.to_le_bytes()).collect();
        let index_view = add_view(&mut bin, &index_bytes, Some(34963), None);
        let index_accessor = add_accessor(format!(
            r#"{{"bufferView":{index_view},"componentType":5125,"count":{},"type":"SCALAR"}}"#,
            surface.triangles.len() * 3
        ));
        primitives.push(format!(
            r#"{{"attributes":{{{}}},"indices":{index_accessor},"material":{}}}"#,
            attributes.join(","),
            surface.material
        ));
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let extras = serde_json::json!({
        "night": mesh.night,
        "buildings": mesh.footprints.iter().map(|footprint| serde_json::json!({
            "ring": footprint.ring.iter().map(|[east, north]| [(east * 100.0).round() / 100.0, (north * 100.0).round() / 100.0]).collect::<Vec<_>>(),
            "nature": footprint.nature,
            "usage": footprint.usage,
            "floors": footprint.floors,
            "height": footprint.height,
        })).collect::<Vec<_>>(),
    });
    let json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"lidar-scene","copyright":"IGN LiDAR HD, BD ORTHO and BD TOPO, Licence Ouverte 2.0"}},"extensionsUsed":["KHR_materials_unlit","KHR_mesh_quantization"],"extensionsRequired":["KHR_mesh_quantization"],"scene":0,"scenes":[{{"nodes":[0],"extras":{extras}}}],"nodes":[{{"mesh":0,"name":"scene","scale":[{scale},{scale},{scale}]}}],"meshes":[{{"primitives":[{}]}}],"materials":[{}],"textures":[{}],"images":[{}],"samplers":[{{"magFilter":9729,"minFilter":9987,"wrapS":33071,"wrapT":33071}},{{"magFilter":9729,"minFilter":9987,"wrapS":10497,"wrapT":10497}}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
        primitives.join(","),
        materials.join(","),
        textures.join(","),
        images.join(","),
        accessors.join(","),
        buffer_views.join(","),
        bin.len()
    );
    let mut json = json.into_bytes();
    while json.len() % 4 != 0 {
        json.push(b' ');
    }

    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&json);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    Ok(glb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facades::{Look, Material, Openings};
    use crate::mesh::{FacadeSurface, Footprint};

    fn square_on(photo_side: u32) -> (Mesh, RgbImage) {
        let mesh = Mesh {
            ground_positions: vec![[0.0, 0.0, 0.0], [100.0, 0.0, 0.0], [100.0, 100.0, 0.0], [0.0, 100.0, 0.0]],
            ground_uvs: vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]],
            ground_colors: vec![[1.0, 1.0, 1.0]; 4],
            ground_triangles: vec![[0, 1, 2], [0, 2, 3]],
            painted_positions: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 3.0], [0.0, 1.0, 3.0]],
            painted_colors: vec![[0.2, 0.5, 0.2]; 3],
            painted_triangles: vec![[0, 1, 2]],
            facades: vec![FacadeSurface {
                look: Look::plain(Openings::Windows, Material::Brick),
                positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 3.0]],
                uvs: vec![[0.0, 0.0], [0.3, 0.0], [0.3, -1.0]],
                colors: vec![[0.8, 0.5, 0.4]; 3],
                triangles: vec![[0, 1, 2]],
            }],
            footprints: vec![Footprint {
                ring: vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 0.0]],
                nature: "Indifférenciée".to_string(),
                usage: "Résidentiel".to_string(),
                floors: Some(5.0),
                height: Some(16.0),
            }],
            night: false,
        };
        (mesh, RgbImage::new(photo_side, photo_side))
    }

    #[test]
    fn a_glb_file_starts_with_its_signature_and_states_its_own_length() {
        let (mesh, photo) = square_on(4);

        let glb = glb_bytes(&mesh, &photo).unwrap();

        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
        assert_eq!(glb.len() % 4, 0);
    }

    #[test]
    fn the_scene_tells_the_viewer_whether_it_is_night_and_what_each_building_is() {
        let (mesh, photo) = square_on(4);

        let glb = glb_bytes(&mesh, &photo).unwrap();

        let json_length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        let json: serde_json::Value = serde_json::from_slice(&glb[20..20 + json_length]).unwrap();
        let extras = &json["scenes"][0]["extras"];
        assert_eq!(extras["night"], false);
        assert_eq!(extras["buildings"][0]["usage"], "Résidentiel");
        assert_eq!(extras["buildings"][0]["ring"][1][0], 10.0);
    }

    #[test]
    fn vertex_colors_are_stored_in_linear_light_as_gltf_wants_so_a_mid_gray_shade_stays_mid_gray_on_screen() {
        assert!((linear_light(0.5) - 0.214).abs() < 0.001);
        assert_eq!(linear_light(1.0), 1.0);
        assert_eq!(linear_light(0.0), 0.0);
    }

    #[test]
    fn a_photo_too_large_for_one_texture_is_shared_out_among_several_with_the_ground_kept_whole() {
        let (mesh, photo) = square_on(6000);

        let parts = ground_parts(&mesh, &photo);

        assert_eq!(parts.len(), 4);
        assert!(parts.iter().all(|part| part.photo.width() <= MAX_TEXTURE && part.photo.height() <= MAX_TEXTURE));
        assert_eq!(parts.iter().map(|part| part.triangles.len()).sum::<usize>(), 2);
    }
}
