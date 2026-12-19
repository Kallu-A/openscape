# lidar-scene

Type a French address, get a colored 3D scene of the place, in Rust, from open data only.

```sh
lidar-scene "place du capitole toulouse" --radius 100
```

The scene is written to `res/place-du-capitole-31000-toulouse.ply`, or wherever `-o` says.

The scene comes from the airborne laser scan of France ([LiDAR HD](https://geoservices.ign.fr/lidarhd), 10 to 50 points per square meter), colored with the aerial photo ([BD ORTHO](https://geoservices.ign.fr/bdortho), 20 cm per pixel). Both are published by IGN under the Licence Ouverte 2.0: free to use, share and sell, as long as you credit "IGN".

## How it works

1. The address becomes Lambert-93 coordinates through the [Géoplateforme geocoder](https://geoservices.ign.fr/documentation/services/services-geoplateforme/geocodage).
2. The LiDAR HD tile index (WFS `IGNF_LIDAR-HD_METADONNEE:metadata`) gives the 1 km tile(s) under the square.
3. Tiles are Cloud Optimized Point Clouds (COPC): only the parts of the file inside the square are downloaded, with HTTP range requests, a few MB instead of the whole 250 MB tile.
4. The aerial photo of the same square comes from the Géoplateforme WMS.
5. Each point takes the color of the pixel right above it. Noise and artefact points are dropped.
6. The scene is centered on the address, lowest point at zero, Z up, in meters, and written as a binary PLY.

No API key, no account. Everything after the download runs on your machine.

## Open the result

- [Blender](https://www.blender.org/) 4 or later: File > Import > Stanford PLY, then show the points with a Geometry Nodes "Mesh to Points" and the `Col` attribute as color.
- [CloudCompare](https://www.cloudcompare.org/) or [MeshLab](https://www.meshlab.net/): open the file directly.

## Requirements

- Rust 1.95 or later.
- Network access, to the `data.geopf.fr` services.
- A place covered by LiDAR HD: most of mainland France by now, see the coverage on the [LiDAR HD page](https://geoservices.ign.fr/lidarhd).

## Layout

```text
src/main.rs           command line
src/geoplateforme.rs  IGN services: geocoder, LiDAR tile index, aerial photo
src/range_reader.rs   reads a remote file piece by piece with HTTP range requests
src/scene.rs          LiDAR points inside the square, colored with the photo
src/ply.rs            PLY export
```

## Limits

- The aerial photo is not a true orthophoto: building tops lean a little, and walls get the color of the roof or of the street next to them.
- Large squares get heavy fast: about 2 million points for `--radius 100` in a city center, 18 million for `--radius 300`.

## Ideas

- A mesh, and GLB export for the web.
- Color walls from the class of their points.
- Elevation model (MNT) for places LiDAR HD does not cover yet.

## License

Code: MIT or Apache-2.0, at your option. Data: IGN, Licence Ouverte 2.0.
