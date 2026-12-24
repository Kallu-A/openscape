use super::{Surface, container, up_y};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};

const MAX_CHUNK_VERTICES: usize = 65_535;
pub const ARRAY_BUFFER: u32 = 34962;
pub const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const SHORT: u32 = 5122;
const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;
pub const UNSIGNED_INT: u32 = 5125;
pub const FLOAT: u32 = 5126;
const LINEAR: u32 = 9729;
const LINEAR_MIPMAP_LINEAR: u32 = 9987;
const CLAMP_TO_EDGE: u32 = 33071;
const REPEAT: u32 = 10497;
pub const PHOTO_SAMPLER: usize = 0;
pub const FACADE_SAMPLER: usize = 1;

#[derive(Default)]
pub struct Document {
    bin: Vec<u8>,
    buffer_views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    materials: Vec<Value>,
    primitives: Vec<Value>,
    landscape: Vec<Value>,
    buildings: BTreeMap<usize, Vec<Value>>,
    material_of: HashMap<String, usize>,
    plain: bool,
}

impl Document {
    pub fn new(plain: bool) -> Self {
        Document {
            plain,
            ..Document::default()
        }
    }

    fn view(&mut self, bytes: &[u8], target: Option<u32>, stride: Option<usize>) -> usize {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut view =
            json!({ "buffer": 0, "byteOffset": self.bin.len(), "byteLength": bytes.len() });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        if let Some(stride) = stride {
            view["byteStride"] = json!(stride);
        }
        self.bin.extend_from_slice(bytes);
        self.buffer_views.push(view);
        self.buffer_views.len() - 1
    }

    fn accessor(&mut self, accessor: Value) -> usize {
        self.accessors.push(accessor);
        self.accessors.len() - 1
    }

    pub fn texture(&mut self, bytes: &[u8], mime: &str, sampler: usize) -> usize {
        let view = self.view(bytes, None, None);
        self.images
            .push(json!({ "bufferView": view, "mimeType": mime }));
        let image = self.images.len() - 1;
        self.textures
            .push(json!({ "source": image, "sampler": sampler }));
        self.textures.len() - 1
    }

    pub fn add(&mut self, surface: &Surface, scale: f32) {
        let uv_range = surface.uvs.map(|uvs| {
            let (low, high) = surface.triangles.iter().flatten().map(|&vertex| uvs[vertex as usize]).fold(
                ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]),
                |(low, high), uv| ([low[0].min(uv[0]), low[1].min(uv[1])], [high[0].max(uv[0]), high[1].max(uv[1])]),
            );
            (low, [0, 1].map(|k| (high[k] - low[k]).max(1e-6)))
        });
        for chunk in chunks(surface.triangles) {
            let count = chunk.vertices.len();
            let quantized: Vec<[i16; 3]> = chunk
                .vertices
                .iter()
                .map(|&vertex| {
                    up_y(surface.positions[vertex]).map(|value| (value / scale).round() as i16)
                })
                .collect();
            let (min, max) =
                quantized
                    .iter()
                    .fold(([i16::MAX; 3], [i16::MIN; 3]), |(min, max), position| {
                        (
                            [0, 1, 2].map(|k| min[k].min(position[k])),
                            [0, 1, 2].map(|k| max[k].max(position[k])),
                        )
                    });
            let triangles: Vec<[u16; 3]> = chunk
                .triangles
                .iter()
                .copied()
                .filter(|triangle| {
                    let [a, b, c] = triangle.map(|corner| quantized[corner as usize].map(i64::from));
                    let (ab, ac) = ([0, 1, 2].map(|k| b[k] - a[k]), [0, 1, 2].map(|k| c[k] - a[k]));
                    [
                        ab[1] * ac[2] - ab[2] * ac[1],
                        ab[2] * ac[0] - ab[0] * ac[2],
                        ab[0] * ac[1] - ab[1] * ac[0],
                    ] != [0, 0, 0]
                })
                .collect();
            if triangles.is_empty() {
                continue;
            }
            let position = if self.plain {
                let points: Vec<[f32; 3]> = chunk.vertices.iter().map(|&vertex| up_y(surface.positions[vertex])).collect();
                let (low, high) = points.iter().fold(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]), |(low, high), point| {
                    ([0, 1, 2].map(|k| low[k].min(point[k])), [0, 1, 2].map(|k| high[k].max(point[k])))
                });
                let bytes: Vec<u8> = points.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
                let view = self.view(&bytes, Some(ARRAY_BUFFER), None);
                self.accessor(json!({
                    "bufferView": view, "componentType": FLOAT, "count": count, "type": "VEC3", "min": low, "max": high,
                }))
            } else {
                let bytes: Vec<u8> = quantized
                    .iter()
                    .flat_map(|position| {
                        position
                            .iter()
                            .flat_map(|value| value.to_le_bytes())
                            .chain([0, 0])
                    })
                    .collect();
                let view = self.view(&bytes, Some(ARRAY_BUFFER), Some(8));
                self.accessor(json!({
                    "bufferView": view, "componentType": SHORT, "count": count, "type": "VEC3", "min": min, "max": max,
                }))
            };
            let mut attributes = json!({ "POSITION": position });

            let mut base_color = None;
            if let (Some(uvs), Some((low, span))) = (surface.uvs, uv_range) {
                let chunk_uvs: Vec<[f32; 2]> =
                    chunk.vertices.iter().map(|&vertex| uvs[vertex]).collect();
                if self.plain {
                    let bytes: Vec<u8> = chunk_uvs.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
                    let view = self.view(&bytes, Some(ARRAY_BUFFER), None);
                    attributes["TEXCOORD_0"] = json!(self.accessor(json!({
                        "bufferView": view, "componentType": FLOAT, "count": count, "type": "VEC2",
                    })));
                    base_color = surface.texture.map(|texture| json!({ "index": texture }));
                } else {
                    let bytes: Vec<u8> = chunk_uvs
                        .iter()
                        .flat_map(|uv| {
                            [0, 1].map(|k| (((uv[k] - low[k]) / span[k]) * 65_535.0).round() as u16)
                        })
                        .flat_map(|value| value.to_le_bytes())
                        .collect();
                    let view = self.view(&bytes, Some(ARRAY_BUFFER), None);
                    attributes["TEXCOORD_0"] = json!(self.accessor(json!({
                        "bufferView": view, "componentType": UNSIGNED_SHORT, "normalized": true, "count": count, "type": "VEC2",
                    })));
                    base_color = surface.texture.map(|texture| {
                        json!({ "index": texture, "extensions": { "KHR_texture_transform": { "offset": low, "scale": span } } })
                    });
                }
            }
            if let Some(colors) = surface.colors {
                let bytes: Vec<u8> = chunk
                    .vertices
                    .iter()
                    .flat_map(|&vertex| {
                        colors[vertex]
                            .map(|channel| (linear_light(channel) * 255.0).round() as u8)
                            .into_iter()
                            .chain([0])
                    })
                    .collect();
                let view = self.view(&bytes, Some(ARRAY_BUFFER), Some(4));
                attributes["COLOR_0"] = json!(self.accessor(json!({
                    "bufferView": view, "componentType": UNSIGNED_BYTE, "normalized": true, "count": count, "type": "VEC3",
                })));
            }
            let bytes: Vec<u8> = triangles
                .iter()
                .flatten()
                .flat_map(|index| index.to_le_bytes())
                .collect();
            let view = self.view(&bytes, Some(ELEMENT_ARRAY_BUFFER), None);
            let indices = self.accessor(json!({
                "bufferView": view, "componentType": UNSIGNED_SHORT, "count": triangles.len() * 3, "type": "SCALAR",
            }));

            let mut appearance = json!({ "metallicFactor": 0, "roughnessFactor": 1 });
            if let Some(base_color) = base_color {
                appearance["baseColorTexture"] = base_color;
            }
            let material = json!({
                "name": surface.name,
                "pbrMetallicRoughness": appearance,
                "doubleSided": true,
                "extensions": { "KHR_materials_unlit": {} },
            });
            let key = material.to_string();
            let material = match self.material_of.get(&key) {
                Some(&index) => index,
                None => {
                    self.materials.push(material);
                    self.material_of.insert(key, self.materials.len() - 1);
                    self.materials.len() - 1
                }
            };
            let primitive =
                json!({ "attributes": attributes, "indices": indices, "material": material });
            if surface.landscape {
                self.landscape.push(primitive);
            } else if let Some(building) = surface.building {
                self.buildings.entry(building).or_default().push(primitive);
            } else {
                self.primitives.push(primitive);
            }
        }
    }

    pub fn into_glb(mut self, extras: Value, credit: &str, scale: f32) -> Vec<u8> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let scale = if self.plain { 1.0 } else { scale };
        let scene_parts: Vec<(String, Vec<Value>)> = std::iter::once(("scene mesh".to_string(), self.primitives))
            .chain(self.buildings.into_iter().map(|(building, primitives)| (format!("building {building}"), primitives)))
            .filter(|(_, primitives)| !primitives.is_empty())
            .collect();
        let landscape_parts: Vec<(String, Vec<Value>)> = std::iter::once(("landscape mesh".to_string(), self.landscape))
            .filter(|(_, primitives)| !primitives.is_empty())
            .collect();
        let mut meshes: Vec<Value> = Vec::new();
        let mut nodes: Vec<Value> = Vec::new();
        let mut roots = Vec::new();
        for (name, parts) in [("scene", scene_parts), ("landscape", landscape_parts)] {
            if parts.is_empty() {
                continue;
            }
            let holder = nodes.len();
            roots.push(holder);
            let children: Vec<usize> = (0..parts.len()).map(|index| holder + 1 + index).collect();
            nodes.push(json!({ "name": name, "children": children }));
            for (part, primitives) in parts {
                meshes.push(json!({ "name": part, "primitives": primitives }));
                nodes.push(json!({ "name": part, "mesh": meshes.len() - 1, "scale": [scale, scale, scale] }));
            }
        }
        let mut document = json!({
            "asset": { "version": "2.0", "generator": "openscape", "copyright": credit },
            "extensionsUsed": ["KHR_materials_unlit", "KHR_mesh_quantization", "KHR_texture_transform"],
            "extensionsRequired": ["KHR_mesh_quantization", "KHR_texture_transform"],
            "scene": 0,
            "scenes": [{ "nodes": roots, "extras": extras }],
            "nodes": nodes,
            "meshes": meshes,
            "materials": self.materials,
            "textures": self.textures,
            "images": self.images,
            "samplers": [
                { "magFilter": LINEAR, "minFilter": LINEAR_MIPMAP_LINEAR, "wrapS": CLAMP_TO_EDGE, "wrapT": CLAMP_TO_EDGE },
                { "magFilter": LINEAR, "minFilter": LINEAR_MIPMAP_LINEAR, "wrapS": REPEAT, "wrapT": REPEAT },
            ],
            "accessors": self.accessors,
            "bufferViews": self.buffer_views,
            "buffers": [{ "byteLength": self.bin.len() }],
        });
        if self.plain {
            document["extensionsUsed"] = json!(["KHR_materials_unlit"]);
            if let Some(fields) = document.as_object_mut() {
                fields.remove("extensionsRequired");
            }
        }
        container(document, self.bin)
    }
}

fn linear_light(shade: f32) -> f32 {
    let shade = shade.clamp(0.0, 1.0);
    if shade <= 0.04045 {
        shade / 12.92
    } else {
        ((shade + 0.055) / 1.055).powf(2.4)
    }
}

struct Chunk {
    vertices: Vec<usize>,
    triangles: Vec<[u16; 3]>,
}

fn chunks(triangles: &[[u32; 3]]) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    let mut current = Chunk {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    let mut renumbered: HashMap<u32, u16> = HashMap::new();
    for triangle in triangles {
        let fresh = triangle
            .iter()
            .filter(|vertex| !renumbered.contains_key(vertex))
            .count();
        if current.vertices.len() + fresh > MAX_CHUNK_VERTICES {
            chunks.push(std::mem::replace(
                &mut current,
                Chunk {
                    vertices: Vec::new(),
                    triangles: Vec::new(),
                },
            ));
            renumbered.clear();
        }
        let corners = triangle.map(|vertex| {
            *renumbered.entry(vertex).or_insert_with(|| {
                current.vertices.push(vertex as usize);
                (current.vertices.len() - 1) as u16
            })
        });
        current.triangles.push(corners);
    }
    if !current.triangles.is_empty() {
        chunks.push(current);
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertex_colors_are_stored_in_linear_light_as_gltf_wants_so_a_mid_gray_shade_stays_mid_gray_on_screen()
     {
        assert!((linear_light(0.5) - 0.214).abs() < 0.001);
        assert_eq!(linear_light(1.0), 1.0);
        assert_eq!(linear_light(0.0), 0.0);
    }

    #[test]
    fn a_surface_too_large_for_16_bit_indices_is_cut_into_pieces_that_keep_every_triangle() {
        let triangles: Vec<[u32; 3]> = (0..40_000)
            .map(|index| [3 * index, 3 * index + 1, 3 * index + 2])
            .collect();

        let pieces = chunks(&triangles);

        assert_eq!(pieces.len(), 2);
        assert!(
            pieces
                .iter()
                .all(|piece| piece.vertices.len() <= MAX_CHUNK_VERTICES)
        );
        assert_eq!(
            pieces
                .iter()
                .map(|piece| piece.triangles.len())
                .sum::<usize>(),
            40_000
        );
    }
}
