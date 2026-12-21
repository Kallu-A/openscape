use crate::facades;
use crate::roofing;
use crate::mesh::{Footprint, Mesh};
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage, imageops};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

const MAX_TEXTURE: u32 = 4096;
const TEXTURE_MARGIN: u32 = 256;
const PHOTO_QUALITY: u8 = 80;
const MAX_CHUNK_VERTICES: usize = 65_535;

pub fn write(path: &Path, mesh: &Mesh, photo: &RgbImage, plain: bool) -> io::Result<()> {
    fs::write(path, glb_bytes(mesh, photo, plain).map_err(io::Error::other)?)
}

pub fn write_collision(path: &Path, mesh: &Mesh) -> io::Result<()> {
    fs::write(path, collision_bytes(mesh))
}

fn collision_bytes(mesh: &Mesh) -> Vec<u8> {
    let points: Vec<[f32; 3]> = mesh.collision_positions.iter().map(|&position| up_y(position)).collect();
    let (min, max) = points.iter().fold(([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]), |(min, max), point| {
        ([0, 1, 2].map(|k| min[k].min(point[k])), [0, 1, 2].map(|k| max[k].max(point[k])))
    });
    let mut bin: Vec<u8> = points.iter().flatten().flat_map(|value| value.to_le_bytes()).collect();
    let positions_length = bin.len();
    bin.extend(mesh.collision_triangles.iter().flatten().flat_map(|index| index.to_le_bytes()));
    let document = json!({
        "asset": { "version": "2.0", "generator": "openscape", "copyright": mesh.provenance.credit },
        "scene": 0,
        "scenes": [{ "nodes": [0] }],
        "nodes": [{ "name": "collision", "mesh": 0 }],
        "meshes": [{ "name": "collision", "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1 }] }],
        "accessors": [
            { "bufferView": 0, "componentType": FLOAT, "count": points.len(), "type": "VEC3", "min": min, "max": max },
            { "bufferView": 1, "componentType": UNSIGNED_INT, "count": mesh.collision_triangles.len() * 3, "type": "SCALAR" },
        ],
        "bufferViews": [
            { "buffer": 0, "byteOffset": 0, "byteLength": positions_length, "target": ARRAY_BUFFER },
            { "buffer": 0, "byteOffset": positions_length, "byteLength": bin.len() - positions_length, "target": ELEMENT_ARRAY_BUFFER },
        ],
        "buffers": [{ "byteLength": bin.len() }],
    });
    container(document, bin)
}

struct Surface<'a> {
    name: String,
    positions: &'a [[f32; 3]],
    triangles: &'a [[u32; 3]],
    uvs: Option<&'a [[f32; 2]]>,
    colors: Option<&'a [[f32; 3]]>,
    texture: Option<usize>,
    landscape: bool,
    building: Option<usize>,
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

const ARRAY_BUFFER: u32 = 34962;
const ELEMENT_ARRAY_BUFFER: u32 = 34963;
const SHORT: u32 = 5122;
const UNSIGNED_BYTE: u32 = 5121;
const UNSIGNED_SHORT: u32 = 5123;
const UNSIGNED_INT: u32 = 5125;
const FLOAT: u32 = 5126;
const LINEAR: u32 = 9729;
const LINEAR_MIPMAP_LINEAR: u32 = 9987;
const CLAMP_TO_EDGE: u32 = 33071;
const REPEAT: u32 = 10497;
const PHOTO_SAMPLER: usize = 0;
const FACADE_SAMPLER: usize = 1;

#[derive(Default)]
struct Document {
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

    fn texture(&mut self, bytes: &[u8], mime: &str, sampler: usize) -> usize {
        let view = self.view(bytes, None, None);
        self.images
            .push(json!({ "bufferView": view, "mimeType": mime }));
        let image = self.images.len() - 1;
        self.textures
            .push(json!({ "source": image, "sampler": sampler }));
        self.textures.len() - 1
    }

    fn add(&mut self, surface: &Surface, scale: f32) {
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

    fn into_glb(mut self, extras: Value, credit: &str, scale: f32) -> Vec<u8> {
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

fn container(document: Value, mut bin: Vec<u8>) -> Vec<u8> {
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    let mut json = document.to_string().into_bytes();
    while !json.len().is_multiple_of(4) {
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

fn up_y([east, north, up]: [f32; 3]) -> [f32; 3] {
    [east, up, -north]
}

fn within_texture_limit(photo: &RgbImage) -> RgbImage {
    let (width, height) = photo.dimensions();
    let largest = width.max(height);
    if largest <= MAX_TEXTURE {
        return photo.clone();
    }
    let shrink = MAX_TEXTURE as f64 / largest as f64;
    imageops::resize(
        photo,
        ((width as f64 * shrink) as u32).max(1),
        ((height as f64 * shrink) as u32).max(1),
        imageops::FilterType::Triangle,
    )
}

fn jpeg(image: &RgbImage) -> Result<Vec<u8>, image::ImageError> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, PHOTO_QUALITY).encode_image(image)?;
    Ok(bytes)
}

fn scene_extras(mesh: &Mesh, eras: &[(String, usize)]) -> Value {
    let centimeters = |value: f32| (value * 100.0).round() / 100.0;
    json!({
        "night": mesh.night,
        "winter": mesh.winter,
        "country": mesh.provenance.country,
        "coordinates": mesh.provenance.coordinates,
        "origin": [mesh.origin[0], mesh.origin[1]],
        "lowest": mesh.origin[2],
        "latitude": mesh.latitude,
        "longitude": mesh.longitude,
        "bare": mesh.bare.as_ref().map(|bare| json!({
            "west": bare.west,
            "east": bare.east,
            "south": bare.south,
            "north": bare.north,
            "columns": bare.columns,
            "heights": bare.heights,
        })),
        "photo_area": mesh.photo_area,
        "history": eras.iter().map(|(era, texture)| json!({ "era": era, "texture": texture })).collect::<Vec<_>>(),
        "buildings": mesh.footprints.iter().map(|footprint| json!({
            "ring": footprint.ring.iter().map(|&[east, north]| [centimeters(east), centimeters(north)]).collect::<Vec<_>>(),
            "base": centimeters(footprint.base),
            "top": centimeters(footprint.top),
            "nature": footprint.nature,
            "usage": footprint.usage,
            "floors": footprint.floors,
            "height": footprint.height,
            "roof": footprint.roof.map(|roof| roof.name()),
            "solar": footprint.sun.map(|sun| json!({
                "mean": sun.mean.round(),
                "best": sun.best.round(),
                "well_placed_area": sun.well_placed_area.round(),
            })),
            "price": footprint.price.map(|price| json!({
                "per_square_meter": price.per_square_meter.round(),
                "sales": price.sales,
                "years": [price.first_year, price.last_year],
            })),
            "record": footprint.facts.as_ref().map(|facts| json!({
                "built": facts.built,
                "energy": facts.energy.map(String::from),
                "walls": facts.walls,
                "roof": facts.roof,
            })),
        })).collect::<Vec<_>>(),
        "solar": {
            "ideal": mesh.solar_ideal.round(),
            "samples": mesh.solar.iter().map(|&[east, north, up, energy, slope_east, slope_north]| [
                centimeters(east),
                centimeters(north),
                centimeters(up),
                energy.round(),
                centimeters(slope_east),
                centimeters(slope_north),
            ]).collect::<Vec<_>>(),
        },
        "streets": mesh.streets.iter().map(|street| json!({
            "name": street.name,
            "width": street.width,
            "line": street.points.iter().map(|&point| point.map(centimeters)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "railways": mesh.railways.iter().map(|railway| json!({
            "nature": railway.nature,
            "line": railway.points.iter().map(|&point| point.map(centimeters)).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
        "water": mesh.waters.iter().map(|water| json!({
            "level": centimeters(water.level),
            "rings": water.rings.iter().map(|ring| {
                ring.iter().map(|&point| point.map(centimeters)).collect::<Vec<_>>()
            }).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

fn glb_bytes(mesh: &Mesh, photo: &RgbImage, plain: bool) -> Result<Vec<u8>, image::ImageError> {
    let parts = ground_parts(mesh, photo);
    let jpegs: Vec<Result<Vec<u8>, image::ImageError>> =
        parts.par_iter().map(|part| jpeg(&part.photo)).collect();
    let pngs: Vec<Result<Vec<u8>, image::ImageError>> = mesh
        .facades
        .par_iter()
        .map(|facade| {
            let mut png = Vec::new();
            facades::texture(facade.look, mesh.night)
                .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
            Ok(png)
        })
        .collect();
    let roof_pngs: Vec<Result<Vec<u8>, image::ImageError>> = mesh
        .roofs
        .par_iter()
        .map(|roof| {
            let mut png = Vec::new();
            roofing::texture(roof.roofing)
                .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)?;
            Ok(png)
        })
        .collect();

    let old_jpegs: Vec<Result<Vec<u8>, image::ImageError>> = mesh
        .history
        .par_iter()
        .map(|(_, photo)| jpeg(&within_texture_limit(photo)))
        .collect();

    let mut document = Document {
        plain,
        ..Document::default()
    };
    let mut eras = Vec::new();
    for ((era, _), bytes) in mesh.history.iter().zip(old_jpegs) {
        eras.push((era.clone(), document.texture(&bytes?, "image/jpeg", PHOTO_SAMPLER)));
    }
    let footprints = Footprints::new(&mesh.footprints);
    let split = |triangles: &[[u32; 3]], positions: &[[f32; 3]], reach: f32| {
        if plain {
            footprints.split(triangles, positions, reach)
        } else {
            (triangles.to_vec(), BTreeMap::new())
        }
    };
    let ground_pieces: Vec<_> = parts.iter().map(|part| split(&part.triangles, &part.positions, 0.0)).collect();
    let facade_pieces: Vec<_> = mesh.facades.iter().map(|facade| split(&facade.triangles, &facade.positions, WALL_REACH)).collect();
    let roof_pieces: Vec<_> = mesh.roofs.iter().map(|roof| split(&roof.triangles, &roof.positions, WALL_REACH)).collect();

    let mut surfaces = Vec::new();
    for ((part, bytes), (rest, owned)) in parts.iter().zip(jpegs).zip(&ground_pieces) {
        let texture = Some(document.texture(&bytes?, "image/jpeg", PHOTO_SAMPLER));
        for (building, triangles) in std::iter::once((None, rest)).chain(owned.iter().map(|(building, triangles)| (Some(*building), triangles))) {
            surfaces.push(Surface {
                name: "aerial photo".to_string(),
                positions: &part.positions,
                triangles,
                uvs: Some(&part.uvs),
                colors: Some(&part.colors),
                texture,
                landscape: false,
                building,
            });
        }
    }
    if let Some(horizon) = &mesh.horizon {
        surfaces.push(Surface {
            name: "horizon".to_string(),
            positions: &horizon.positions,
            triangles: &horizon.triangles,
            uvs: Some(&horizon.uvs),
            colors: Some(&horizon.colors),
            texture: Some(document.texture(&jpeg(&horizon.photo)?, "image/jpeg", PHOTO_SAMPLER)),
            landscape: true,
            building: None,
        });
    }
    surfaces.push(Surface {
        name: "painted".to_string(),
        positions: &mesh.painted_positions,
        triangles: &mesh.painted_triangles,
        uvs: None,
        colors: Some(&mesh.painted_colors),
        texture: None,
        landscape: false,
        building: None,
    });
    for ((facade, png), (rest, owned)) in mesh.facades.iter().zip(pngs).zip(&facade_pieces) {
        let texture = Some(document.texture(&png?, "image/png", FACADE_SAMPLER));
        for (building, triangles) in std::iter::once((None, rest)).chain(owned.iter().map(|(building, triangles)| (Some(*building), triangles))) {
            surfaces.push(Surface {
                name: format!("{:?} {:?} facade", facade.look.material, facade.look.openings),
                positions: &facade.positions,
                triangles,
                uvs: Some(&facade.uvs),
                colors: Some(&facade.colors),
                texture,
                landscape: false,
                building,
            });
        }
    }
    for ((roof, png), (rest, owned)) in mesh.roofs.iter().zip(roof_pngs).zip(&roof_pieces) {
        let texture = Some(document.texture(&png?, "image/png", FACADE_SAMPLER));
        for (building, triangles) in std::iter::once((None, rest)).chain(owned.iter().map(|(building, triangles)| (Some(*building), triangles))) {
            surfaces.push(Surface {
                name: format!("{} roof", roof.roofing.name()),
                positions: &roof.positions,
                triangles,
                uvs: Some(&roof.uvs),
                colors: Some(&roof.colors),
                texture,
                landscape: false,
                building,
            });
        }
    }

    let extent = surfaces
        .iter()
        .flat_map(|surface| surface.positions.iter())
        .flat_map(|&position| up_y(position))
        .fold(0.0_f32, |extent, value| extent.max(value.abs()));
    let scale = (extent / 32_000.0).max(1e-6);
    for surface in surfaces.iter().filter(|surface| !surface.triangles.is_empty()) {
        document.add(surface, scale);
    }
    Ok(document.into_glb(scene_extras(mesh, &eras), &mesh.provenance.credit, scale))
}

const WALL_REACH: f32 = 1.5;

type Split = (Vec<[u32; 3]>, BTreeMap<usize, Vec<[u32; 3]>>);

struct Footprints<'a> {
    rings: Vec<&'a [[f32; 2]]>,
    boxes: Vec<([f32; 2], [f32; 2])>,
}

impl<'a> Footprints<'a> {
    fn new(footprints: &'a [Footprint]) -> Self {
        let rings: Vec<&[[f32; 2]]> = footprints.iter().map(|footprint| footprint.ring.as_slice()).collect();
        let boxes = rings
            .iter()
            .map(|ring| {
                ring.iter().fold(([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]), |(low, high), point| {
                    ([low[0].min(point[0]), low[1].min(point[1])], [high[0].max(point[0]), high[1].max(point[1])])
                })
            })
            .collect();
        Footprints { rings, boxes }
    }

    fn owner(&self, [x, y]: [f32; 2], reach: f32) -> Option<usize> {
        let near = |index: usize, margin: f32| {
            let (low, high) = self.boxes[index];
            x >= low[0] - margin && x <= high[0] + margin && y >= low[1] - margin && y <= high[1] + margin
        };
        (0..self.rings.len())
            .find(|&index| near(index, 0.0) && encloses(self.rings[index], x, y))
            .or_else(|| {
                (0..self.rings.len())
                    .filter(|&index| reach > 0.0 && near(index, reach))
                    .map(|index| (index, distance_to(self.rings[index], [x, y])))
                    .filter(|&(_, distance)| distance <= reach)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|(index, _)| index)
            })
    }

    fn split(&self, triangles: &[[u32; 3]], positions: &[[f32; 3]], reach: f32) -> Split {
        let mut rest = Vec::new();
        let mut owned: BTreeMap<usize, Vec<[u32; 3]>> = BTreeMap::new();
        for &triangle in triangles {
            let corners = triangle.map(|vertex| positions[vertex as usize]);
            let middle = [0, 1].map(|k| (corners[0][k] + corners[1][k] + corners[2][k]) / 3.0);
            match self.owner(middle, reach) {
                Some(building) => owned.entry(building).or_default().push(triangle),
                None => rest.push(triangle),
            }
        }
        (rest, owned)
    }
}

fn encloses(ring: &[[f32; 2]], x: f32, y: f32) -> bool {
    let mut inside = false;
    for (index, &[ax, ay]) in ring.iter().enumerate() {
        let [bx, by] = ring[(index + ring.len() - 1) % ring.len()];
        if (ay > y) != (by > y) && x < ax + (y - ay) / (by - ay) * (bx - ax) {
            inside = !inside;
        }
    }
    inside
}

fn distance_to(ring: &[[f32; 2]], point: [f32; 2]) -> f32 {
    ring.windows(2)
        .map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            let along = [to[0] - from[0], to[1] - from[1]];
            let length = along[0] * along[0] + along[1] * along[1];
            let share = if length > 0.0 {
                (((point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1]) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (from[0] + along[0] * share - point[0]).hypot(from[1] + along[1] * share - point[1])
        })
        .fold(f32::INFINITY, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::building::Material;
    use crate::facades::{Look, Openings};
    use crate::mesh::{FacadeSurface, Footprint, Horizon};

    fn square_on(photo_side: u32) -> (Mesh, RgbImage) {
        let mesh = Mesh {
            ground_positions: vec![
                [0.0, 0.0, 0.0],
                [100.0, 0.0, 0.0],
                [100.0, 100.0, 0.0],
                [0.0, 100.0, 0.0],
            ],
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
                base: 0.0,
                top: 16.0,
                nature: "Indifférenciée".to_string(),
                usage: "Résidentiel".to_string(),
                floors: Some(5.0),
                height: Some(16.0),
                roof: None,
                building: 0,
                sun: None,
                price: None,
                facts: None,
            }],
            origin: [842_000.0, 6_519_000.0, 160.0],
            ..Mesh::default()
        };
        (mesh, RgbImage::new(photo_side, photo_side))
    }

    fn json_of(glb: &[u8]) -> serde_json::Value {
        let json_length = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
        serde_json::from_slice(&glb[20..20 + json_length]).unwrap()
    }

    #[test]
    fn a_glb_file_starts_with_its_signature_and_states_its_own_length() {
        let (mesh, photo) = square_on(4);

        let glb = glb_bytes(&mesh, &photo, false).unwrap();

        assert_eq!(&glb[0..4], b"glTF");
        assert_eq!(
            u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
            glb.len()
        );
        assert_eq!(glb.len() % 4, 0);
    }

    #[test]
    fn the_scene_tells_the_viewer_where_it_is_whether_it_is_night_and_what_each_building_is() {
        let (mesh, photo) = square_on(4);

        let extras = &json_of(&glb_bytes(&mesh, &photo, false).unwrap())["scenes"][0]["extras"];

        assert_eq!(extras["night"], false);
        assert_eq!(extras["origin"][0], 842_000.0);
        assert_eq!(extras["buildings"][0]["usage"], "Résidentiel");
        assert_eq!(extras["buildings"][0]["ring"][1][0], 10.0);
        assert_eq!(extras["buildings"][0]["top"], 16.0);
    }

    #[test]
    fn a_game_export_needs_no_extension_and_keeps_true_meters() {
        let (mesh, photo) = square_on(4);

        let json = json_of(&glb_bytes(&mesh, &photo, true).unwrap());

        assert!(json.get("extensionsRequired").is_none());
        assert_eq!(json["extensionsUsed"], json!(["KHR_materials_unlit"]));
        assert!(json["nodes"].as_array().unwrap().iter().all(|node| node.get("scale").is_none_or(|scale| scale == &json!([1.0, 1.0, 1.0]))));
        let position = &json["accessors"][json["meshes"][0]["primitives"][0]["attributes"]["POSITION"].as_u64().unwrap() as usize];
        assert_eq!(position["componentType"], FLOAT);
        assert_eq!(position["max"][0], 100.0);
    }

    #[test]
    fn a_game_export_holds_each_building_in_its_own_object_sharing_the_materials() {
        let (mesh, photo) = square_on(4);

        let json = json_of(&glb_bytes(&mesh, &photo, true).unwrap());

        let names: Vec<&str> = json["nodes"].as_array().unwrap().iter().map(|node| node["name"].as_str().unwrap()).collect();
        assert!(names.contains(&"building 0"));
        assert!(names.contains(&"scene mesh"));
        let building = json["nodes"].as_array().unwrap().iter().find(|node| node["name"] == "building 0").unwrap();
        assert!(!json["meshes"][building["mesh"].as_u64().unwrap() as usize]["primitives"].as_array().unwrap().is_empty());
        let materials: Vec<String> = json["materials"].as_array().unwrap().iter().map(|material| material.to_string()).collect();
        let mut distinct = materials.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), materials.len());
    }

    #[test]
    fn the_collision_mesh_is_a_bare_triangle_list_a_game_engine_reads_as_a_collider() {
        let (mut mesh, _) = square_on(4);
        mesh.collision_positions = vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 2.0]];
        mesh.collision_triangles = vec![[0, 1, 2]];

        let glb = collision_bytes(&mesh);

        let json = json_of(&glb);
        assert_eq!(json["nodes"][0]["name"], "collision");
        assert!(json.get("materials").is_none());
        assert_eq!(json["accessors"][1]["count"], 3);
        assert_eq!(json["accessors"][0]["max"][1], 2.0);
        assert_eq!(glb.len() % 4, 0);
    }

    #[test]
    fn the_landscape_comes_as_its_own_object_so_an_import_can_leave_it_out() {
        let (mut mesh, photo) = square_on(4);
        mesh.horizon = Some(Horizon {
            photo: RgbImage::new(2, 2),
            positions: vec![[0.0, 0.0, 0.0], [500.0, 0.0, 0.0], [0.0, 500.0, 0.0]],
            uvs: vec![[0.0, 0.0]; 3],
            colors: vec![[1.0; 3]; 3],
            triangles: vec![[0, 1, 2]],
        });

        let json = json_of(&glb_bytes(&mesh, &photo, false).unwrap());

        let names: Vec<&str> = json["scenes"][0]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| json["nodes"][node.as_u64().unwrap() as usize]["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["scene", "landscape"]);
        assert!(json["nodes"][0].get("scale").is_none());
        assert_eq!(json["meshes"][1]["primitives"].as_array().unwrap().len(), 1);
        assert_eq!(json["scenes"][0]["nodes"], json!([0, 2]));
    }

    #[test]
    fn vertex_colors_are_stored_in_linear_light_as_gltf_wants_so_a_mid_gray_shade_stays_mid_gray_on_screen()
     {
        assert!((linear_light(0.5) - 0.214).abs() < 0.001);
        assert_eq!(linear_light(1.0), 1.0);
        assert_eq!(linear_light(0.0), 0.0);
    }

    #[test]
    fn a_photo_too_large_for_one_texture_is_shared_out_among_several_with_the_ground_kept_whole() {
        let (mesh, photo) = square_on(6000);

        let parts = ground_parts(&mesh, &photo);

        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|part| part.photo.width() <= MAX_TEXTURE && part.photo.height() <= MAX_TEXTURE));
        assert_eq!(
            parts.iter().map(|part| part.triangles.len()).sum::<usize>(),
            2
        );
    }

    #[test]
    fn a_small_patch_of_ground_only_carries_the_piece_of_photo_under_it() {
        let (mut mesh, photo) = square_on(1000);
        mesh.ground_uvs = vec![[0.1, 0.3], [0.3, 0.3], [0.3, 0.1], [0.1, 0.1]];

        let parts = ground_parts(&mesh, &photo);

        assert_eq!(parts.len(), 1);
        assert!(parts[0].photo.width() <= 201 && parts[0].photo.height() <= 201);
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
