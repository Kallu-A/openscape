use crate::facades;
use crate::mesh::Mesh;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage};
use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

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

fn glb_bytes(mesh: &Mesh, photo: &RgbImage) -> Result<Vec<u8>, image::ImageError> {
    let mut photo_jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut photo_jpeg, 90).encode_image(photo)?;
    let mut bin: Vec<u8> = Vec::new();
    let mut buffer_views = Vec::new();
    let mut accessors = Vec::new();
    let mut primitives = Vec::new();

    let mut add_view = |bin: &mut Vec<u8>, bytes: &[u8], target: Option<u32>| -> usize {
        while bin.len() % 4 != 0 {
            bin.push(0);
        }
        let offset = bin.len();
        bin.extend_from_slice(bytes);
        let target = target.map_or(String::new(), |target| format!(r#","target":{target}"#));
        buffer_views.push(format!(
            r#"{{"buffer":0,"byteOffset":{offset},"byteLength":{}{target}}}"#,
            bytes.len()
        ));
        buffer_views.len() - 1
    };
    let mut add_accessor = |accessor: String| -> usize {
        accessors.push(accessor);
        accessors.len() - 1
    };
    let unlit = r#""doubleSided":true,"extensions":{"KHR_materials_unlit":{}}"#;

    let photo_view = add_view(&mut bin, &photo_jpeg, None);
    let mut images = vec![format!(r#"{{"bufferView":{photo_view},"mimeType":"image/jpeg"}}"#)];
    let mut textures = vec![r#"{"source":0,"sampler":0}"#.to_string()];
    let mut materials = vec![
        format!(
            r#"{{"name":"aerial photo","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"metallicFactor":0,"roughnessFactor":1}},{unlit}}}"#
        ),
        format!(r#"{{"name":"trees","pbrMetallicRoughness":{{"metallicFactor":0,"roughnessFactor":1}},{unlit}}}"#),
    ];
    let mut surfaces = vec![
        Surface {
            positions: &mesh.ground_positions,
            triangles: &mesh.ground_triangles,
            uvs: Some(&mesh.ground_uvs),
            colors: Some(&mesh.ground_colors),
            material: 0,
        },
        Surface {
            positions: &mesh.painted_positions,
            triangles: &mesh.painted_triangles,
            uvs: None,
            colors: Some(&mesh.painted_colors),
            material: 1,
        },
    ];
    for facade in &mesh.facades {
        let mut png = Vec::new();
        facades::texture(facade.look).write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
        let view = add_view(&mut bin, &png, None);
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

    for surface in surfaces {
        if surface.positions.is_empty() || surface.triangles.is_empty() {
            continue;
        }
        let up_y: Vec<[f32; 3]> = surface.positions.iter().map(|&[east, north, up]| [east, up, -north]).collect();
        let (min, max) = up_y.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(min, max), p| {
            (
                [min[0].min(p[0]), min[1].min(p[1]), min[2].min(p[2])],
                [max[0].max(p[0]), max[1].max(p[1]), max[2].max(p[2])],
            )
        });
        let vertex_count = up_y.len();
        let position_bytes: Vec<u8> = up_y.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
        let position_view = add_view(&mut bin, &position_bytes, Some(34962));
        let mut attributes = vec![format!(
            r#""POSITION":{}"#,
            add_accessor(format!(
                r#"{{"bufferView":{position_view},"componentType":5126,"count":{vertex_count},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
                min[0], min[1], min[2], max[0], max[1], max[2]
            ))
        )];
        if let Some(uvs) = surface.uvs {
            let bytes: Vec<u8> = uvs.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
            let view = add_view(&mut bin, &bytes, Some(34962));
            attributes.push(format!(
                r#""TEXCOORD_0":{}"#,
                add_accessor(format!(r#"{{"bufferView":{view},"componentType":5126,"count":{vertex_count},"type":"VEC2"}}"#))
            ));
        }
        if let Some(colors) = surface.colors {
            let bytes: Vec<u8> = colors.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
            let view = add_view(&mut bin, &bytes, Some(34962));
            attributes.push(format!(
                r#""COLOR_0":{}"#,
                add_accessor(format!(r#"{{"bufferView":{view},"componentType":5126,"count":{vertex_count},"type":"VEC3"}}"#))
            ));
        }
        let index_bytes: Vec<u8> = surface.triangles.iter().flatten().flat_map(|index| index.to_le_bytes()).collect();
        let index_view = add_view(&mut bin, &index_bytes, Some(34963));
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

    let json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"lidar-scene","copyright":"IGN LiDAR HD, BD ORTHO and BD TOPO, Licence Ouverte 2.0"}},"extensionsUsed":["KHR_materials_unlit"],"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"scene"}}],"meshes":[{{"primitives":[{}]}}],"materials":[{}],"textures":[{}],"images":[{}],"samplers":[{{"magFilter":9729,"minFilter":9987,"wrapS":33071,"wrapT":33071}},{{"magFilter":9729,"minFilter":9987,"wrapS":10497,"wrapT":10497}}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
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
    use crate::mesh::FacadeSurface;

    #[test]
    fn a_glb_file_starts_with_its_signature_and_states_its_own_length() {
        let mesh = Mesh {
            ground_positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            ground_uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            ground_colors: vec![[1.0, 1.0, 1.0]; 3],
            ground_triangles: vec![[0, 1, 2]],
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
        };

        let glb = glb_bytes(&mesh, &RgbImage::new(4, 4)).unwrap();

        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
        assert_eq!(glb.len() % 4, 0);
    }
}
