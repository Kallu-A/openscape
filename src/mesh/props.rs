use super::{Crown, Mesh, local, paint};
use crate::geo::geometry::noise;
use crate::photo::sunlight;
use crate::relief::Lamp;
use crate::relief::roofs::Chimney;
use crate::relief::trees::Tree;
use std::f64::consts::PI;

pub(super) fn add_lamp(mesh: &mut Mesh, lamp: &Lamp, origin: [f64; 3]) {
    let pole = 0.08;
    let first = mesh.painted_positions.len() as u32;
    for z in [lamp.ground, lamp.top - 0.2] {
        for side in 0..6 {
            let azimuth = side as f64 * PI / 3.0;
            let outward = [azimuth.cos(), azimuth.sin()];
            let position = [lamp.x + pole * outward[0], lamp.y + pole * outward[1], z];
            paint(
                mesh,
                local(position, origin),
                [60.0, 62.0, 66.0].map(|channel| channel * sunlight(Some(outward))),
            );
        }
    }
    for side in 0..6 {
        let next = (side + 1) % 6;
        mesh.painted_triangles
            .push([first + side, first + next, first + 6 + next]);
        mesh.painted_triangles
            .push([first + side, first + 6 + next, first + 6 + side]);
    }
    mesh.lamp_heads.push(mesh.painted_positions.len() as u32);
    add_box(
        mesh,
        [lamp.x - 0.22, lamp.y - 0.22, lamp.top - 0.25],
        [lamp.x + 0.22, lamp.y + 0.22, lamp.top],
        [205.0, 205.0, 195.0],
        origin,
    );
}

fn add_box(mesh: &mut Mesh, low: [f64; 3], high: [f64; 3], color: [f64; 3], origin: [f64; 3]) {
    let [west, south, bottom] = low;
    let [east, north, top] = high;
    let faces = [
        (
            [
                [west, south, bottom],
                [east, south, bottom],
                [east, south, top],
                [west, south, top],
            ],
            Some([0.0, -1.0]),
        ),
        (
            [
                [east, south, bottom],
                [east, north, bottom],
                [east, north, top],
                [east, south, top],
            ],
            Some([1.0, 0.0]),
        ),
        (
            [
                [east, north, bottom],
                [west, north, bottom],
                [west, north, top],
                [east, north, top],
            ],
            Some([0.0, 1.0]),
        ),
        (
            [
                [west, north, bottom],
                [west, south, bottom],
                [west, south, top],
                [west, north, top],
            ],
            Some([-1.0, 0.0]),
        ),
        (
            [
                [west, south, top],
                [east, south, top],
                [east, north, top],
                [west, north, top],
            ],
            None,
        ),
        (
            [
                [west, south, bottom],
                [west, north, bottom],
                [east, north, bottom],
                [east, south, bottom],
            ],
            None,
        ),
    ];
    for (corners, outward) in faces {
        let first = mesh.painted_positions.len() as u32;
        for corner in corners {
            paint(
                mesh,
                local(corner, origin),
                color.map(|channel| channel * sunlight(outward)),
            );
        }
        mesh.painted_triangles.push([first, first + 1, first + 2]);
        mesh.painted_triangles.push([first, first + 2, first + 3]);
    }
}

const TALLEST_CHIMNEY: f64 = 2.5;

pub(super) fn add_chimney(mesh: &mut Mesh, chimney: &Chimney, masonry: [f64; 3], origin: [f64; 3]) {
    let [west, south] = chimney.low;
    let [east, north] = chimney.high;
    let (bottom, top) = (chimney.base - 0.3, chimney.top.min(chimney.base + TALLEST_CHIMNEY));
    let sides = [
        ([[west, south], [east, south]], [0.0, -1.0]),
        ([[east, south], [east, north]], [1.0, 0.0]),
        ([[east, north], [west, north]], [0.0, 1.0]),
        ([[west, north], [west, south]], [-1.0, 0.0]),
    ];
    for ([a, b], outward) in sides {
        let first = mesh.painted_positions.len() as u32;
        let color = masonry.map(|channel| channel * 0.85 * sunlight(Some(outward)));
        for [x, y, z] in [
            [a[0], a[1], bottom],
            [b[0], b[1], bottom],
            [b[0], b[1], top],
            [a[0], a[1], top],
        ] {
            paint(mesh, local([x, y, z], origin), color);
        }
        mesh.painted_triangles.push([first, first + 1, first + 2]);
        mesh.painted_triangles.push([first, first + 2, first + 3]);
    }
    let first = mesh.painted_positions.len() as u32;
    for [x, y] in [[west, south], [east, south], [east, north], [west, north]] {
        paint(mesh, local([x, y, top], origin), [80.0, 68.0, 62.0]);
    }
    mesh.painted_triangles.push([first, first + 1, first + 2]);
    mesh.painted_triangles.push([first, first + 2, first + 3]);
}

pub(super) fn leafy(photo_color: [f64; 3]) -> [f64; 3] {
    let foliage = [70.0, 100.0, 55.0];
    let brightness = photo_color.iter().sum::<f64>() / foliage.iter().sum::<f64>();
    [0, 1, 2].map(|channel| 0.4 * photo_color[channel] + 0.6 * foliage[channel] * brightness)
}

pub(super) fn add_tree(mesh: &mut Mesh, tree: &Tree, crown_color: [f64; 3], origin: [f64; 3]) {
    let radius = tree.crown_radius;
    let depth = tree.height * 0.35;
    let crown_center = [tree.x, tree.y, tree.ground + tree.height - depth];
    let crown_bottom = tree.ground + tree.height - 2.0 * depth;

    if tree.conifer {
        let radius = (tree.height * 0.22).clamp(1.2, 4.0).min(radius);
        let color = crown_color.map(|channel| channel * 0.8);
        let apex = [tree.x, tree.y, tree.ground + tree.height];
        let skirt = tree.ground + 0.2 * tree.height;
        let segments = 10;
        let first = mesh.painted_positions.len() as u32;
        paint(mesh, local(apex, origin), color);
        for segment in 0..segments {
            let azimuth = segment as f64 * 2.0 * PI / segments as f64;
            let outward = [azimuth.cos(), azimuth.sin()];
            let position = [
                tree.x + radius * outward[0],
                tree.y + radius * outward[1],
                skirt,
            ];
            paint(
                mesh,
                local(position, origin),
                color.map(|channel| channel * 0.55 * sunlight(Some(outward))),
            );
        }
        paint(
            mesh,
            local([tree.x, tree.y, skirt], origin),
            color.map(|channel| channel * 0.35),
        );
        for segment in 0..segments {
            let next = (segment + 1) % segments;
            mesh.painted_triangles
                .push([first, first + 1 + segment, first + 1 + next]);
            mesh.painted_triangles.push([
                first + 1 + segments,
                first + 1 + next,
                first + 1 + segment,
            ]);
        }
        let end = mesh.painted_positions.len() as u32;
        mesh.crowns.push(Crown {
            first,
            end,
            conifer: true,
        });
        add_trunk(mesh, tree, skirt, origin);
        return;
    }
    let first = mesh.painted_positions.len() as u32;

    let chance = noise(tree.x, tree.y, 0.0);
    let side_lobes = if radius < 2.0 || chance < 0.4 {
        0
    } else if chance < 0.75 {
        1
    } else {
        2
    };
    if side_lobes == 0 {
        add_crown_lobe(mesh, crown_center, radius, depth, crown_color, origin);
    } else {
        add_crown_lobe(mesh, crown_center, 0.8 * radius, depth, crown_color, origin);
        for lobe in 0..side_lobes {
            let azimuth = chance * 2.0 * PI + lobe as f64 * 2.0 * PI / 3.0;
            let center = [
                crown_center[0] + 0.4 * radius * azimuth.cos(),
                crown_center[1] + 0.4 * radius * azimuth.sin(),
                crown_center[2] - 0.2 * depth,
            ];
            let shade = 0.9 + 0.1 * lobe as f64;
            add_crown_lobe(
                mesh,
                center,
                0.6 * radius,
                0.75 * depth,
                crown_color.map(|channel| channel * shade),
                origin,
            );
        }
    }
    let end = mesh.painted_positions.len() as u32;
    mesh.crowns.push(Crown {
        first,
        end,
        conifer: false,
    });

    add_trunk(mesh, tree, crown_bottom, origin);
}

fn add_trunk(mesh: &mut Mesh, tree: &Tree, crown_bottom: f64, origin: [f64; 3]) {
    let trunk_radius = 0.15 + 0.01 * tree.height;
    let first = mesh.painted_positions.len() as u32;
    for z in [tree.ground, crown_bottom] {
        for side in 0..6 {
            let azimuth = side as f64 * PI / 3.0;
            let outward = [azimuth.cos(), azimuth.sin()];
            let position = [
                tree.x + trunk_radius * outward[0],
                tree.y + trunk_radius * outward[1],
                z,
            ];
            paint(
                mesh,
                local(position, origin),
                [95.0, 75.0, 55.0].map(|channel| channel * sunlight(Some(outward))),
            );
        }
    }
    for side in 0..6 {
        let next = (side + 1) % 6;
        mesh.painted_triangles
            .push([first + side, first + next, first + 6 + next]);
        mesh.painted_triangles
            .push([first + side, first + 6 + next, first + 6 + side]);
    }
}

fn add_crown_lobe(
    mesh: &mut Mesh,
    center: [f64; 3],
    radius: f64,
    depth: f64,
    color: [f64; 3],
    origin: [f64; 3],
) {
    let segments = 8;
    let rings = 4;

    let first = mesh.painted_positions.len() as u32;
    let crown_vertex = |mesh: &mut Mesh, normal: [f64; 3]| {
        let position = [
            center[0] + radius * normal[0],
            center[1] + radius * normal[1],
            center[2] + depth * normal[2],
        ];
        let light = 0.35
            + 0.65 * ((normal[2] + 1.0) / 2.0).powf(0.7)
            + 0.1 * (-(normal[0] + normal[1]) * 0.71).max(0.0);
        paint(
            mesh,
            local(position, origin),
            color.map(|channel| channel * light),
        );
    };
    crown_vertex(mesh, [0.0, 0.0, 1.0]);
    for ring in 1..=rings {
        let polar = ring as f64 * PI / (rings + 1) as f64;
        for segment in 0..segments {
            let azimuth = segment as f64 * 2.0 * PI / segments as f64;
            crown_vertex(
                mesh,
                [
                    polar.sin() * azimuth.cos(),
                    polar.sin() * azimuth.sin(),
                    polar.cos(),
                ],
            );
        }
    }
    crown_vertex(mesh, [0.0, 0.0, -1.0]);

    let ring_start = |ring: u32| first + 1 + (ring - 1) * segments;
    let bottom = first + 1 + rings * segments;
    for segment in 0..segments {
        let next = (segment + 1) % segments;
        mesh.painted_triangles
            .push([first, ring_start(1) + segment, ring_start(1) + next]);
        for ring in 1..rings {
            let (upper, lower) = (ring_start(ring), ring_start(ring + 1));
            mesh.painted_triangles
                .push([upper + segment, lower + segment, lower + next]);
            mesh.painted_triangles
                .push([upper + segment, lower + next, upper + next]);
        }
        mesh.painted_triangles.push([
            bottom,
            ring_start(rings) + next,
            ring_start(rings) + segment,
        ]);
    }
}
