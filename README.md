# lidar-scene

Type a French address, get a colored 3D scene of the place, in Rust, from open data only.

```sh
lidar-scene "place du capitole toulouse" --radius 100
```

Two files land in `res/` (or wherever `-o` says):

- `place-du-capitole-31000-toulouse.ply`: the LiDAR points themselves, colored, for point cloud tools.
- `place-du-capitole-31000-toulouse.glb`: a continuous mesh for the web and game engines, the aerial photo on roofs and ground, plain shaded facades on the walls.

The scene comes from the airborne laser scan of France ([LiDAR HD](https://geoservices.ign.fr/lidarhd), 10 to 50 points per square meter), colored with the aerial photo ([BD ORTHO](https://geoservices.ign.fr/bdortho), 20 cm per pixel). All are published by IGN under the Licence Ouverte 2.0: free to use, share and sell, as long as you credit "IGN".

## How it works

1. The address becomes Lambert-93 coordinates through the [Géoplateforme geocoder](https://geoservices.ign.fr/documentation/services/services-geoplateforme/geocodage).
2. The LiDAR HD tile index (WFS `IGNF_LIDAR-HD_METADONNEE:metadata`) gives the 1 km tile(s) under the square.
3. Tiles are Cloud Optimized Point Clouds (COPC): only the parts of the file inside the square are downloaded, with HTTP range requests, a few MB instead of the whole 250 MB tile.
4. The aerial photo of the same square comes from the Géoplateforme WMS, and the outlines of its buildings from the BD TOPO WFS.
5. The aerial photo is not taken straight down everywhere: building tops lean a little away from where the plane was. The lean is measured by sliding the roof edges found in the LiDAR over the edges seen on the photo, and kept where they match best.
6. Each point the photo sees, the highest one at its place once the lean is applied, takes the color of its pixel. Since the plane looked a little sideways, the photo also shows the walls facing it, and their points get their real color too. Points the photo cannot see, the other walls and the ground under trees, get a color from their LiDAR class: for walls, the median color the photo shows on the walls of the same building, found with the [BD TOPO](https://geoservices.ign.fr/bdtopo) building outlines (windows and shutters weigh little), or of all the walls in the square when the photo shows too little of that building; so brick next to stone, building by building; shaded by the way the wall faces the sun. Noise and artefact points are dropped.
7. The scene is centered on the address, lowest point at zero, in meters, and written as a binary PLY (Z up) that states it has no face, so viewers draw points and do not join them.
8. For the GLB, the highest point of every 50 cm cell, trees left aside, becomes a vertex of one continuous surface, holes filled from their neighbors: the laser goes through the leaves, so the ground under the trees is real. The surface is textured with the aerial photo, lean corrected. Steep steps become walls in the facade color measured on their own building, shaded by the way they face the sun: the photo, taken from above, would only show stretched streaks on them. Each tree top found in the LiDAR (a local peak more than 3 m above the ground) becomes a model tree, a trunk and a round crown sized from its height, colored like its own top on the photo, lighter on top. Materials are unlit: the photo already holds the sunlight. Y up, as glTF wants.

No API key, no account. Everything after the download runs on your machine.

## Open the result

- [Blender](https://www.blender.org/) 4 or later: File > Import > Stanford PLY, then show the points with a Geometry Nodes "Mesh to Points" and the `Col` attribute as color.
- [CloudCompare](https://www.cloudcompare.org/) or [MeshLab](https://www.meshlab.net/): open the file directly. Every point carries a normal, so the lighting shows the shapes; turn lighting off to see the plain photo colors.
- Viewers made for meshes only may join the points into triangles: use one of the above for the PLY, and open the GLB anywhere else.
- The GLB opens in any glTF viewer, in Blender (File > Import > glTF 2.0), Godot, Unity (glTFast), Unreal or Three.js.

## Requirements

- Rust 1.95 or later.
- Network access, to the `data.geopf.fr` services.
- A place covered by LiDAR HD: most of mainland France by now, see the coverage on the [LiDAR HD page](https://geoservices.ign.fr/lidarhd).

## Layout

```text
src/main.rs           command line
src/geoplateforme.rs  IGN services: geocoder, LiDAR tile index, aerial photo
src/range_reader.rs   reads a remote file piece by piece with HTTP range requests
src/scene.rs          LiDAR points inside the square, colored with the photo or by class
src/grid.rs           height grids: highest point, ground level
src/relief.rs         measures how much roofs lean on the aerial photo
src/mesh.rs           continuous surface: textured roofs and ground, facade walls, model trees
src/trees.rs          finds the trees: peaks of the high vegetation
src/ply.rs            PLY export (points)
src/glb.rs            GLB export (mesh, photo embedded)
```

## Limits

- Walls get one plain color per building, not their real look: the aerial photo only sees them at a steep angle. Street-level photos ([Panoramax](https://panoramax.fr)) could show them, one day.
- Trees are models, not their real shape: close trees in a row can merge into one.
- The roof lean is measured once for the whole square. Where the aerial photo is stitched from two flights, part of the roofs keep a small offset.
- Large squares get heavy fast: about 1.4 million points for `--radius 100` in a city center, 12 million for `--radius 300`.

## Ideas

- Straight building outlines instead of 50 cm steps, from the BD TOPO building footprints.
- Collision mesh and lighter levels of detail for games.
- Elevation model (MNT) for places LiDAR HD does not cover yet.

## License

Code: MIT or Apache-2.0, at your option. Data: IGN, Licence Ouverte 2.0.
