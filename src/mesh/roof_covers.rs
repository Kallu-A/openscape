use super::{Mesh, local};
use crate::relief::roofing::Roofing;

const TEXTURE_METERS: f64 = 2.0;
const FLAT_SLOPE: f64 = 0.05;

pub struct RoofSurface {
    pub roofing: Roofing,
    pub positions: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub colors: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
}

pub(super) fn add_roof_cell(
    mesh: &mut Mesh,
    roofing: Roofing,
    tint: [f64; 3],
    corners: [[f64; 3]; 4],
    shades: [[f32; 3]; 4],
    cell: f64,
    origin: [f64; 3],
) {
    let [a, b, c, d] = corners;
    let slope = [
        ((b[2] - a[2]) + (c[2] - d[2])) / (2.0 * cell),
        ((d[2] - a[2]) + (c[2] - b[2])) / (2.0 * cell),
    ];
    add_roof_polygon(mesh, roofing, tint, &corners, &shades, slope, origin);
}

pub(super) fn add_roof_polygon(
    mesh: &mut Mesh,
    roofing: Roofing,
    tint: [f64; 3],
    corners: &[[f64; 3]],
    shades: &[[f32; 3]],
    [slope_east, slope_north]: [f64; 2],
    origin: [f64; 3],
) {
    let index = match mesh.roofs.iter().position(|roof| roof.roofing == roofing) {
        Some(index) => index,
        None => {
            mesh.roofs.push(RoofSurface {
                roofing,
                positions: Vec::new(),
                uvs: Vec::new(),
                colors: Vec::new(),
                triangles: Vec::new(),
            });
            mesh.roofs.len() - 1
        }
    };
    let surface = &mut mesh.roofs[index];
    let steep = slope_east.hypot(slope_north);
    let (across, down) = if steep < FLAT_SLOPE {
        ([1.0, 0.0], [0.0, 1.0])
    } else {
        let down = [-slope_east / steep, -slope_north / steep];
        ([-down[1], down[0]], down)
    };
    let stretch = (1.0 + steep * steep).sqrt();

    let first = surface.positions.len() as u32;
    for (&corner, shade) in corners.iter().zip(shades) {
        let position = local(corner, origin);
        let [east, north] = [f64::from(position[0]), f64::from(position[1])];
        surface.positions.push(position);
        surface.uvs.push([
            ((east * across[0] + north * across[1]) / TEXTURE_METERS) as f32,
            ((east * down[0] + north * down[1]) * stretch / TEXTURE_METERS) as f32,
        ]);
        surface.colors.push([0, 1, 2].map(|k| (tint[k] / 255.0) as f32 * shade[k]));
    }
    for corner in 1..corners.len() as u32 - 1 {
        surface.triangles.push([first, first + corner, first + corner + 1]);
    }
}
