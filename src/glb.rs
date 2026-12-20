use crate::facades;
use crate::roofing;
use crate::mesh::Mesh;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage, imageops};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

const MAX_TEXTURE: u32 = 4096;
const TEXTURE_MARGIN: u32 = 256;
const PHOTO_QUALITY: u8 = 80;
const MAX_CHUNK_VERTICES: usize = 65_535;

pub fn write(path: &Path, mesh: &Mesh, photo: &RgbImage) -> io::Result<()> {
    fs::write(path, glb_bytes(mesh, photo).map_err(io::Error::other)?)
}

struct Surface<'a> {
    name: String,
    positions: &'a [[f32; 3]],
    triangles: &'a [[u32; 3]],
    uvs: Option<&'a [[f32; 2]]>,
    colors: Option<&'a [[f32; 3]]>,
    tags: Option<(&'static str, &'a [u16])>,
    texture: Option<usize>,
    landscape: bool,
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
            let position = self.accessor(json!({
                "bufferView": view, "componentType": SHORT, "count": count, "type": "VEC3", "min": min, "max": max,
            }));
            let mut attributes = json!({ "POSITION": position });

            let mut base_color = None;
            if let Some(uvs) = surface.uvs {
                let chunk_uvs: Vec<[f32; 2]> =
                    chunk.vertices.iter().map(|&vertex| uvs[vertex]).collect();
                let low = chunk_uvs.iter().fold([f32::INFINITY; 2], |low, uv| {
                    [low[0].min(uv[0]), low[1].min(uv[1])]
                });
                let high = chunk_uvs.iter().fold([f32::NEG_INFINITY; 2], |high, uv| {
                    [high[0].max(uv[0]), high[1].max(uv[1])]
                });
                let span = [0, 1].map(|k| (high[k] - low[k]).max(1e-6));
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
            if let Some((name, tags)) = surface.tags {
                let bytes: Vec<u8> = chunk
                    .vertices
                    .iter()
                    .flat_map(|&vertex| tags[vertex].to_le_bytes().into_iter().chain([0, 0]))
                    .collect();
                let view = self.view(&bytes, Some(ARRAY_BUFFER), Some(4));
                attributes[name] = json!(self.accessor(json!({
                    "bufferView": view, "componentType": UNSIGNED_SHORT, "count": count, "type": "SCALAR",
                })));
            }
            let bytes: Vec<u8> = chunk
                .triangles
                .iter()
                .flatten()
                .flat_map(|index| index.to_le_bytes())
                .collect();
            let view = self.view(&bytes, Some(ELEMENT_ARRAY_BUFFER), None);
            let indices = self.accessor(json!({
                "bufferView": view, "componentType": UNSIGNED_SHORT, "count": chunk.triangles.len() * 3, "type": "SCALAR",
            }));

            let mut appearance = json!({ "metallicFactor": 0, "roughnessFactor": 1 });
            if let Some(base_color) = base_color {
                appearance["baseColorTexture"] = base_color;
            }
            self.materials.push(json!({
                "name": surface.name,
                "pbrMetallicRoughness": appearance,
                "doubleSided": true,
                "extensions": { "KHR_materials_unlit": {} },
            }));
            let material = self.materials.len() - 1;
            let primitive =
                json!({ "attributes": attributes, "indices": indices, "material": material });
            if surface.landscape {
                self.landscape.push(primitive);
            } else {
                self.primitives.push(primitive);
            }
        }
    }

    fn into_glb(mut self, extras: Value, credit: &str, scale: f32) -> Vec<u8> {
        while !self.bin.len().is_multiple_of(4) {
            self.bin.push(0);
        }
        let mut meshes = Vec::new();
        let mut nodes = Vec::new();
        for (name, primitives) in [("scene", &self.primitives), ("landscape", &self.landscape)] {
            if !primitives.is_empty() {
                meshes.push(json!({ "name": name, "primitives": primitives }));
                nodes.push(json!({ "mesh": meshes.len() - 1, "name": name, "scale": [scale, scale, scale] }));
            }
        }
        let document = json!({
            "asset": { "version": "2.0", "generator": "openscape", "copyright": credit },
            "extensionsUsed": ["KHR_materials_unlit", "KHR_mesh_quantization", "KHR_texture_transform"],
            "extensionsRequired": ["KHR_mesh_quantization", "KHR_texture_transform"],
            "scene": 0,
            "scenes": [{ "nodes": (0..nodes.len()).collect::<Vec<_>>(), "extras": extras }],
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
        let mut json = document.to_string().into_bytes();
        while !json.len().is_multiple_of(4) {
            json.push(b' ');
        }

        let total = 12 + 8 + json.len() + 8 + self.bin.len();
        let mut glb = Vec::with_capacity(total);
        glb.extend_from_slice(b"glTF");
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&(total as u32).to_le_bytes());
        glb.extend_from_slice(&(json.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&json);
        glb.extend_from_slice(&(self.bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&self.bin);
        glb
    }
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

fn glb_bytes(mesh: &Mesh, photo: &RgbImage) -> Result<Vec<u8>, image::ImageError> {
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

    let mut document = Document::default();
    let mut eras = Vec::new();
    for ((era, _), bytes) in mesh.history.iter().zip(old_jpegs) {
        eras.push((era.clone(), document.texture(&bytes?, "image/jpeg", PHOTO_SAMPLER)));
    }
    let mut surfaces = Vec::new();
    for (part, bytes) in parts.iter().zip(jpegs) {
        surfaces.push(Surface {
            name: "aerial photo".to_string(),
            positions: &part.positions,
            triangles: &part.triangles,
            uvs: Some(&part.uvs),
            colors: Some(&part.colors),
            tags: None,
            texture: Some(document.texture(&bytes?, "image/jpeg", PHOTO_SAMPLER)),
            landscape: false,
        });
    }
    if let Some(horizon) = &mesh.horizon {
        surfaces.push(Surface {
            name: "horizon".to_string(),
            positions: &horizon.positions,
            triangles: &horizon.triangles,
            uvs: Some(&horizon.uvs),
            colors: Some(&horizon.colors),
            tags: None,
            texture: Some(document.texture(&jpeg(&horizon.photo)?, "image/jpeg", PHOTO_SAMPLER)),
            landscape: true,
        });
    }
    let mut trees = vec![0_u16; mesh.painted_positions.len()];
    for &[first, end] in &mesh.trees {
        for flag in &mut trees[first as usize..end as usize] {
            *flag = 1;
        }
    }
    surfaces.push(Surface {
        name: "painted".to_string(),
        positions: &mesh.painted_positions,
        triangles: &mesh.painted_triangles,
        uvs: None,
        colors: Some(&mesh.painted_colors),
        tags: Some(("_TREE", &trees)),
        texture: None,
        landscape: false,
    });
    for (facade, png) in mesh.facades.iter().zip(pngs) {
        surfaces.push(Surface {
            name: format!(
                "{:?} {:?} facade",
                facade.look.material, facade.look.openings
            ),
            positions: &facade.positions,
            triangles: &facade.triangles,
            uvs: Some(&facade.uvs),
            colors: Some(&facade.colors),
            tags: Some(("_BUILDING", &facade.owners)),
            texture: Some(document.texture(&png?, "image/png", FACADE_SAMPLER)),
            landscape: false,
        });
    }
    for (roof, png) in mesh.roofs.iter().zip(roof_pngs) {
        surfaces.push(Surface {
            name: format!("{} roof", roof.roofing.name()),
            positions: &roof.positions,
            triangles: &roof.triangles,
            uvs: Some(&roof.uvs),
            colors: Some(&roof.colors),
            tags: None,
            texture: Some(document.texture(&png?, "image/png", FACADE_SAMPLER)),
            landscape: false,
        });
    }

    let extent = surfaces
        .iter()
        .flat_map(|surface| surface.positions.iter())
        .flat_map(|&position| up_y(position))
        .fold(0.0_f32, |extent, value| extent.max(value.abs()));
    let scale = (extent / 32_000.0).max(1e-6);
    for surface in &surfaces {
        document.add(surface, scale);
    }
    Ok(document.into_glb(scene_extras(mesh, &eras), &mesh.provenance.credit, scale))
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
            trees: vec![[0, 3]],
            facades: vec![FacadeSurface {
                look: Look::plain(Openings::Windows, Material::Brick),
                positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 3.0]],
                uvs: vec![[0.0, 0.0], [0.3, 0.0], [0.3, -1.0]],
                colors: vec![[0.8, 0.5, 0.4]; 3],
                triangles: vec![[0, 1, 2]],
                owners: vec![1; 3],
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

        let glb = glb_bytes(&mesh, &photo).unwrap();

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

        let extras = &json_of(&glb_bytes(&mesh, &photo).unwrap())["scenes"][0]["extras"];

        assert_eq!(extras["night"], false);
        assert_eq!(extras["origin"][0], 842_000.0);
        assert_eq!(extras["buildings"][0]["usage"], "Résidentiel");
        assert_eq!(extras["buildings"][0]["ring"][1][0], 10.0);
        assert_eq!(extras["buildings"][0]["top"], 16.0);
    }

    #[test]
    fn walls_tell_their_building_and_trees_tell_they_are_trees_so_the_viewer_can_take_them_away() {
        let (mesh, photo) = square_on(4);

        let json = json_of(&glb_bytes(&mesh, &photo).unwrap());

        let attributes: Vec<&serde_json::Value> = json["meshes"][0]["primitives"]
            .as_array()
            .unwrap()
            .iter()
            .map(|primitive| &primitive["attributes"])
            .collect();
        let tagged = |name: &str| attributes.iter().filter(|attributes| attributes.get(name).is_some()).count();
        assert_eq!(tagged("_BUILDING"), 1);
        assert_eq!(tagged("_TREE"), 1);
        let accessor = &json["accessors"][attributes.iter().find_map(|attributes| attributes["_BUILDING"].as_u64()).unwrap() as usize];
        assert_eq!(accessor["componentType"], UNSIGNED_SHORT);
        assert_eq!(accessor["count"], 3);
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

        let json = json_of(&glb_bytes(&mesh, &photo).unwrap());

        let names: Vec<&str> = json["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|node| node["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["scene", "landscape"]);
        assert_eq!(json["meshes"][1]["primitives"].as_array().unwrap().len(), 1);
        assert_eq!(json["scenes"][0]["nodes"], json!([0, 1]));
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
