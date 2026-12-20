# openscape

Type an address, get a textured 3D scene of the place, in Rust, from open data only: the airborne laser scan for the shapes, the aerial photo for the colors, the building database for the facades. The data sources depend on the country and plug in behind one trait: see [Countries](#countries) for each country's own sources.

Supported countries (`--country`): `fr` France (default), `ch` Switzerland.

```sh
openscape "place du capitole toulouse"
```

From a clone of the repository, with [Rust](https://www.rust-lang.org/tools/install) 1.95 or later:

```sh
cargo run --release -- "place du capitole toulouse"
```

It writes a colored point cloud (`.ply`) and a textured mesh (`.glb`) in `res/`, or a folder of tiles for large squares. No API key, no account: an internet connection to reach the open data services is all it needs, and downloads are kept on disk for the next runs. Every option is listed in [Options](#options).

## View the result

Open `viewer/index.html` in a recent browser (WebGL 2; it loads Three.js from a CDN, so it needs network access) and drop the GLB, or the tiles folder, on it. Drag to turn, scroll to zoom, click a building, a street or a railway for its details, press F to walk the streets (W A S D, Shift to run, Esc to stop) and M to measure. The panel adds the rest: Flood, Sun and its shadows, Time travel, the Age, Energy, Prices and Solar layers, street names, night sky, a link to the current view, a screenshot or a 20-second fly-over video.

The GLB also opens in Blender, Godot, Unity (glTFast), Unreal or any glTF viewer, and the PLY in CloudCompare or MeshLab.

## How it works

The address is geocoded, and the LiDAR points of the square are downloaded piece by piece (Cloud Optimized Point Clouds, read with HTTP range requests), then colored with the aerial photo. For the mesh, the highest point of every 50 cm cell makes one continuous surface: roofs are fitted to planes inside each building outline, walls stand straight on the outlines with generated facades (floors, windows, shop fronts) tinted with the building's own color, and the trees found in the LiDAR come back as model trees. Each building also gets the yearly sunlight on its roof and, where the country publishes them, its sale prices, construction year and energy label, kept as data for the viewer, so a game engine imports the bare scene. Above a 500 m radius, the scene is built tile by tile, with a light version of each tile for the distance.

## Countries

What each country gives today:

| | France (`fr`) | Switzerland (`ch`) |
|---|---|---|
| Shapes from LiDAR | most of mainland France | the west so far (flown since 2024) |
| Where there is no LiDAR yet | stand-in points: terrain, recorded building heights, flat roofs | the same |
| Photo, facades, trees, water, street names, tram and train | yes | yes |
| Roof textures, night, winter, solar potential | yes | yes |
| Prices | yes | no |
| Age and Time travel | yes | no |
| Energy | yes | no |
| Photos of the past (`--history`) | 1950-1965, 1965-1980, 1980-1995 | no |

The sources behind it:

| | France (`fr`) | Switzerland (`ch`) |
|---|---|---|
| Geocoder | [Géoplateforme](https://geoservices.ign.fr/documentation/services/services-geoplateforme/geocodage) | [geo.admin.ch search](https://api3.geo.admin.ch/services/sdiservices.html#search) |
| LiDAR | [LiDAR HD](https://geoservices.ign.fr/lidarhd) (IGN) | [swissSURFACE3D](https://www.swisstopo.admin.ch/en/height-model-swisssurface3d) (swisstopo) |
| Aerial photo | [BD ORTHO](https://geoservices.ign.fr/bdortho), 20 cm | [SWISSIMAGE](https://www.swisstopo.admin.ch/en/orthoimage-swissimage-10), 10 cm |
| Terrain model | [RGE ALTI](https://geoservices.ign.fr/rgealti), 1 m | [swissALTI3D](https://www.swisstopo.admin.ch/en/height-model-swissalti3d), 2 m |
| Buildings, streets, water, woods, railways | [BD TOPO](https://geoservices.ign.fr/bdtopo) | [OpenStreetMap](https://www.openstreetmap.org), through Overpass |
| Property sales | [DVF](https://explore.data.gouv.fr/fr/immobilier) (DGFiP, geolocated by Etalab) | |
| Construction years, energy labels | [BDNB](https://bdnb.io) (CSTB), BD TOPO when it lacks a year | |
| Photos of the past | IGN historical orthophotos | |
| Credit | "IGN", Licence Ouverte 2.0 | "swisstopo"; "OpenStreetMap contributors", Open Database License |

```sh
openscape --country ch "Place du Molard, Genève"
```

The credits land in the files. OpenStreetMap is read through the public Overpass server, which can be busy: each request is retried, and a run on the same place reuses the cache.

## Limits

- Walls get generic windows, not their real ones.
- Trees are models, not their real shape: close trees in a row can merge into one.
- Where a building outline and the LiDAR roof edge disagree by more than a meter, the steps stay.
- The roof lean on the aerial photo is measured once for the whole square (once per tile with `--tiles`): where the photo is stitched from two flights, part of the roofs keep a small offset.
- Time travel takes away the buildings put up since (each wall knows its building) and leaves out today's trees, but cannot bring back the buildings pulled down or the trees of the time: they only show flat on the old photo.
- Solar figures are for a clear-sky year: they compare roofs rather than promise a yield.
- In one piece, large squares get heavy fast: about 1.4 million points for `--radius 100` in a city center, 12 million for `--radius 300`. With `--tiles` only one tile is held at a time.

## Troubleshooting

- **`no French address matches`**: the geocoder found nothing. Add the town or the postcode, or name a place ("mairie de Vannes").
- **`LiDAR HD does not cover this place yet`**: not an error; the scene is built from the terrain model and recorded building heights, with flat roofs.
- **`failed to lookup address information`, `temporary failure in name resolution`, a connection refused or timed out**: the machine cannot reach the data services (no internet, DNS down, a VPN or proxy in the way). Run again once the connection is back: what was already downloaded is kept.
- **An HTTP 429 or 5xx error**: a service is busy or down. Each request is retried with a growing pause; if it still fails, try again later.
- **`no building outlines`, `no street names`, `no property sales`, `no building records`...**: that one source did not answer; the scene is still written without it.
- **A run keeps failing the same way, or the data was updated since**: add `--no-cache`, or delete the cache folder.
- **The run is slow or runs out of memory**: build with `--release`, and use `--tiles`, which holds one tile at a time whatever the radius.
- **The viewer stays empty**: it needs network access for Three.js; open the browser console (F12) for the error. To open a file by its address, serve the repository (`python -m http.server`) and go to `viewer/index.html?src=../res/<file>.glb`, or `?src=../res/<folder>.tiles/scene.json`.
- **Another glTF viewer refuses the GLB**: it must support `KHR_mesh_quantization`, `KHR_texture_transform` and `KHR_materials_unlit`, as Three.js, Blender, Godot and glTFast do.

## Adding a country

Everything that depends on a country sits behind the `Country` trait in `src/country/mod.rs`: find an address, read the LiDAR points of a square (an empty list when there are none, and the scene falls back to the terrain model), fetch the aerial photo and the terrain model, and list the buildings, water surfaces, vegetation, named streets and railways, and, where the country publishes them, property sales, building records and aerial photos of the past. The rest of the chain works in meters around the address and knows no country.

1. Write `src/country/<country>.rs` with a unit struct implementing `Country`, in the country's own projected coordinate system, in meters, named in `coordinates`. `wms::Service` fetches photos and terrain from a WMS service, `osm` reads buildings, water, woods, streets and railways from OpenStreetMap anywhere, and LiDAR read as COPC works as is.
2. Read the national building database into the generic `Building` (kind, floors, height, wall material, construction year), keeping the source's own words in `nature` and `usage` for the viewer.
3. Give the data credit the license asks for in `credit`; it lands in the files.
4. Register the country by its code in `country::named`, and add its geocoder to `GEOCODERS` in `viewer/index.html`.

`src/country/france.rs` is the worked example.

## Layout

```text
src/main.rs           command line, the steps from address to files, in one piece or tile by tile
src/country/          the Country trait, France, Switzerland, OpenStreetMap, WMS, and Testland for the tests
src/http.rs, cache.rs HTTP requests retried while a service is busy, kept on disk for the next runs
src/progress.rs       what the run shows: steps, progress bar, warnings, final recap
src/scene.rs          LiDAR points inside the square, colored with the photo or by class
src/stand_in.rs       stand-in points where LiDAR is missing
src/relief/           the relief of the square: surfaces, buildings, water, lamp posts, roof lean
src/roofs.rs          roof planes and chimney stacks inside each building outline
src/mesh/             the mesh: ground and roofs, walls, trees and props, landscape, tiles, night and winter
src/facades.rs        facade style of each building and its generated texture
src/roofing.rs        roof material read from the photo and the slope, and its texture
src/solar.rs          sunlight a year on every square meter of roof
src/prices.rs         property sales placed on their building
src/records.rs        building records (year, energy label, materials) placed on their building
src/ply.rs, glb.rs    the two exports
viewer/index.html     the Three.js viewer
tests/fixtures/       small real answers of each source, so `cargo test` runs offline
```

`cargo test` runs offline: the adapters read recorded answers, and the whole chain, from the address to the PLY, the GLB and the tiles, runs on Testland, a made-up country.

## License

The code is dual-licensed under the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option, as is usual for Rust projects. Unless you say otherwise, any contribution you submit is dual-licensed the same way, with no additional terms.

The scenes it writes carry the credit their data asks for (see [Countries](#countries)) in the GLB `asset.copyright` field and the PLY header.

## Options

| Option | Default | What it does |
|---|---|---|
| `<address>` | | Address or place to center the scene on |
| `--country <code>` | `fr` | Country whose open data to use: `fr` or `ch` |
| `--radius <meters>` | `100` | Half the side of the square kept around the address |
| `-o`, `--output <file>` | `res/<address>.ply` | Point cloud to write; the GLB mesh goes next to it |
| `--night` | | Night scene: dark streets and roofs, some windows lit, lamp posts glowing |
| `--winter` | | Winter scene: snow on the ground, roofs and trees (can go with `--night`) |
| `--no-horizon` | | Leave out the low-detail landscape around the scene |
| `--tiles` | on above a 500 m radius | Build and write the scene tile by tile, with a `scene.json` the viewer loads progressively |
| `--tile-size <meters>` | `200` | Side of a tile, a multiple of 10 |
| `--roof-textures` | | Cover the roofs with a clean texture of their material instead of the aerial photo |
| `--history` | | Also keep the aerial photos of the past, for the viewer's Time travel (France) |
| `--no-cache` | | Download everything again instead of reusing the cache (`$OPENSCAPE_CACHE`, or `openscape` in the user cache folder) |
| `-h`, `--help` / `-V`, `--version` | | Show the help or the version |
