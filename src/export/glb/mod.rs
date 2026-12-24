mod document;
mod extras;
mod ground;
mod objects;

use crate::buildings::facades;
use crate::mesh::Mesh;
use crate::relief::roofing;
use document::{ARRAY_BUFFER, Document, ELEMENT_ARRAY_BUFFER, FACADE_SAMPLER, FLOAT, PHOTO_SAMPLER, UNSIGNED_INT};
use extras::scene_extras;
use ground::ground_parts;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage, imageops};
use objects::{Footprints, WALL_REACH};
use rayon::prelude::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Cursor};
use std::path::Path;

const MAX_TEXTURE: u32 = 4096;
const TEXTURE_MARGIN: u32 = 256;
const PHOTO_QUALITY: u8 = 80;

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

    let mut document = Document::new(plain);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buildings::Material;
    use crate::buildings::facades::{Look, Openings};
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

}
