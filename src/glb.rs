use crate::mesh::Mesh;
use std::fs;
use std::io;
use std::path::Path;

pub fn write(path: &Path, mesh: &Mesh, photo_jpeg: &[u8]) -> io::Result<()> {
    fs::write(path, glb_bytes(mesh, photo_jpeg))
}

fn glb_bytes(mesh: &Mesh, photo_jpeg: &[u8]) -> Vec<u8> {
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

    let image_view = add_view(&mut bin, photo_jpeg, None);
    let surfaces = [
        (&mesh.ground_positions, &mesh.ground_triangles, 0),
        (&mesh.painted_positions, &mesh.painted_triangles, 1),
    ];
    for (positions, triangles, material) in surfaces {
        if positions.is_empty() || triangles.is_empty() {
            continue;
        }
        let up_y: Vec<[f32; 3]> = positions.iter().map(|&[east, north, up]| [east, up, -north]).collect();
        let (min, max) = up_y.iter().fold(([f32::MAX; 3], [f32::MIN; 3]), |(min, max), p| {
            (
                [min[0].min(p[0]), min[1].min(p[1]), min[2].min(p[2])],
                [max[0].max(p[0]), max[1].max(p[1]), max[2].max(p[2])],
            )
        });
        let position_bytes: Vec<u8> = up_y.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
        let index_bytes: Vec<u8> = triangles.iter().flatten().flat_map(|index| index.to_le_bytes()).collect();
        let position_view = add_view(&mut bin, &position_bytes, Some(34962));
        let index_view = add_view(&mut bin, &index_bytes, Some(34963));
        let vertex_count = positions.len();
        let position_accessor = add_accessor(format!(
            r#"{{"bufferView":{position_view},"componentType":5126,"count":{vertex_count},"type":"VEC3","min":[{},{},{}],"max":[{},{},{}]}}"#,
            min[0], min[1], min[2], max[0], max[1], max[2]
        ));
        let index_accessor = add_accessor(format!(
            r#"{{"bufferView":{index_view},"componentType":5125,"count":{},"type":"SCALAR"}}"#,
            triangles.len() * 3
        ));

        let (attribute, values, kind) = if material == 0 {
            ("TEXCOORD_0", mesh.ground_uvs.iter().flatten().copied().collect::<Vec<f32>>(), "VEC2")
        } else {
            ("COLOR_0", mesh.painted_colors.iter().flatten().copied().collect::<Vec<f32>>(), "VEC3")
        };
        let value_bytes: Vec<u8> = values.iter().flat_map(|value| value.to_le_bytes()).collect();
        let value_view = add_view(&mut bin, &value_bytes, Some(34962));
        let value_accessor = add_accessor(format!(
            r#"{{"bufferView":{value_view},"componentType":5126,"count":{vertex_count},"type":"{kind}"}}"#
        ));
        primitives.push(format!(
            r#"{{"attributes":{{"POSITION":{position_accessor},"{attribute}":{value_accessor}}},"indices":{index_accessor},"material":{material}}}"#
        ));
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }

    let json = format!(
        r#"{{"asset":{{"version":"2.0","generator":"lidar-scene","copyright":"IGN LiDAR HD and BD ORTHO, Licence Ouverte 2.0"}},"extensionsUsed":["KHR_materials_unlit"],"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"scene"}}],"meshes":[{{"primitives":[{}]}}],"materials":[{{"name":"aerial photo","pbrMetallicRoughness":{{"baseColorTexture":{{"index":0}},"metallicFactor":0,"roughnessFactor":1}},"doubleSided":true,"extensions":{{"KHR_materials_unlit":{{}}}}}},{{"name":"walls and trees","pbrMetallicRoughness":{{"metallicFactor":0,"roughnessFactor":1}},"doubleSided":true,"extensions":{{"KHR_materials_unlit":{{}}}}}}],"textures":[{{"source":0,"sampler":0}}],"images":[{{"bufferView":{image_view},"mimeType":"image/jpeg"}}],"samplers":[{{"magFilter":9729,"minFilter":9987,"wrapS":33071,"wrapT":33071}}],"accessors":[{}],"bufferViews":[{}],"buffers":[{{"byteLength":{}}}]}}"#,
        primitives.join(","),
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
    glb
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glb_file_starts_with_its_signature_and_states_its_own_length() {
        let mesh = Mesh {
            ground_positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            ground_uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
            ground_triangles: vec![[0, 1, 2]],
            painted_positions: vec![[0.0, 0.0, 0.0], [0.0, 0.0, 3.0], [0.0, 1.0, 3.0]],
            painted_colors: vec![[0.8, 0.7, 0.6]; 3],
            painted_triangles: vec![[0, 1, 2]],
        };

        let glb = glb_bytes(&mesh, &[0xFF, 0xD8, 0xFF]);

        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize, glb.len());
        assert_eq!(glb.len() % 4, 0);
    }
}
