use super::{FacadeSurface, Mesh};
use std::collections::{BTreeMap, HashMap};

impl Mesh {
    pub fn split(&self, size: f32) -> Vec<([i32; 2], Mesh)> {
        let key = |[east, north, _]: [f32; 3]| {
            [(east / size).floor() as i32, (north / size).floor() as i32]
        };
        let mut tiles: BTreeMap<[i32; 2], Mesh> = BTreeMap::new();
        let blank = || Mesh {
            origin: self.origin,
            provenance: self.provenance.clone(),
            night: self.night,
            winter: self.winter,
            ..Mesh::default()
        };

        for (place, (vertices, triangles)) in
            share_out(&self.ground_triangles, &self.ground_positions, key)
        {
            let tile = tiles.entry(place).or_insert_with(blank);
            tile.ground_positions = vertices
                .iter()
                .map(|&vertex| self.ground_positions[vertex])
                .collect();
            tile.ground_uvs = vertices
                .iter()
                .map(|&vertex| self.ground_uvs[vertex])
                .collect();
            tile.ground_colors = vertices
                .iter()
                .map(|&vertex| self.ground_colors[vertex])
                .collect();
            tile.ground_triangles = triangles;
        }
        for (place, (vertices, triangles)) in
            share_out(&self.painted_triangles, &self.painted_positions, key)
        {
            let tile = tiles.entry(place).or_insert_with(blank);
            tile.painted_positions = vertices
                .iter()
                .map(|&vertex| self.painted_positions[vertex])
                .collect();
            tile.painted_colors = vertices
                .iter()
                .map(|&vertex| self.painted_colors[vertex])
                .collect();
            tile.painted_triangles = triangles;
        }
        for facade in &self.facades {
            for (place, (vertices, triangles)) in
                share_out(&facade.triangles, &facade.positions, key)
            {
                tiles
                    .entry(place)
                    .or_insert_with(blank)
                    .facades
                    .push(FacadeSurface {
                        look: facade.look,
                        positions: vertices
                            .iter()
                            .map(|&vertex| facade.positions[vertex])
                            .collect(),
                        uvs: vertices.iter().map(|&vertex| facade.uvs[vertex]).collect(),
                        colors: vertices
                            .iter()
                            .map(|&vertex| facade.colors[vertex])
                            .collect(),
                        triangles,
                    });
            }
        }
        for footprint in &self.footprints {
            let count = footprint.ring.len().max(1) as f32;
            let east = footprint.ring.iter().map(|point| point[0]).sum::<f32>() / count;
            let north = footprint.ring.iter().map(|point| point[1]).sum::<f32>() / count;
            if let Some(tile) = tiles.get_mut(&key([east, north, 0.0])) {
                tile.footprints.push(footprint.clone());
            }
        }
        tiles.into_iter().collect()
    }
}

fn share_out(
    triangles: &[[u32; 3]],
    positions: &[[f32; 3]],
    key: impl Fn([f32; 3]) -> [i32; 2],
) -> BTreeMap<[i32; 2], (Vec<usize>, Vec<[u32; 3]>)> {
    let mut shares: BTreeMap<[i32; 2], (Vec<usize>, Vec<[u32; 3]>, HashMap<u32, u32>)> =
        BTreeMap::new();
    for triangle in triangles {
        let corners = triangle.map(|vertex| positions[vertex as usize]);
        let center = [0, 1, 2].map(|k| corners.iter().map(|corner| corner[k]).sum::<f32>() / 3.0);
        let (vertices, renumbered_triangles, renumbered) = shares.entry(key(center)).or_default();
        let renumbered_triangle = triangle.map(|vertex| {
            *renumbered.entry(vertex).or_insert_with(|| {
                vertices.push(vertex as usize);
                vertices.len() as u32 - 1
            })
        });
        renumbered_triangles.push(renumbered_triangle);
    }
    shares
        .into_iter()
        .map(|(place, (vertices, triangles, _))| (place, (vertices, triangles)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Footprint;

    #[test]
    fn a_scene_cut_into_tiles_keeps_every_triangle_once_and_each_building_in_its_own_tile() {
        let mesh = Mesh {
            ground_positions: vec![
                [10.0, 10.0, 0.0],
                [20.0, 10.0, 0.0],
                [10.0, 20.0, 0.0],
                [310.0, 10.0, 0.0],
                [320.0, 10.0, 0.0],
                [310.0, 20.0, 0.0],
            ],
            ground_uvs: vec![[0.0, 0.0]; 6],
            ground_colors: vec![[1.0; 3]; 6],
            ground_triangles: vec![[0, 1, 2], [3, 4, 5]],
            footprints: vec![Footprint {
                ring: vec![[300.0, 0.0], [330.0, 0.0], [330.0, 30.0], [300.0, 30.0]],
                base: 0.0,
                top: 10.0,
                nature: String::new(),
                usage: String::new(),
                floors: None,
                height: None,
            }],
            night: true,
            ..Mesh::default()
        };

        let tiles = mesh.split(200.0);

        assert_eq!(tiles.len(), 2);
        assert!(
            tiles
                .iter()
                .all(|(_, tile)| tile.ground_triangles.len() == 1
                    && tile.ground_positions.len() == 3
                    && tile.night)
        );
        assert_eq!(
            tiles
                .iter()
                .map(|(_, tile)| tile.footprints.len())
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
    }
}
