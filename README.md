# openscape

Type an address, get a textured 3D scene of the place, in Rust, from open data only: the airborne laser scan for the shapes, the aerial photo for the colors, the building database for the facades. The data sources depend on the country and plug in behind one trait: see [Countries](#countries) for each country's own sources.

Supported countries (`--country`): `fr` France (default), `ch` Switzerland, `be` Belgium (Flanders for now), `nl` Netherlands, `pl` Poland.

<p align="center">
  <img src="screen/1-toulouse-capitole.jpg" width="45%" alt="Place du Capitole, Toulouse">
  <img src="screen/2-paris-place-des-vosges-sun.jpg" width="45%" alt="Place des Vosges, Paris, with the sun study shadows">
  <br>
  <img src="screen/3-annecy.webp" width="45%" alt="Annecy, the lake shore and the Pâquier">
  <img src="screen/4-antwerpen-grote-markt.jpg" width="45%" alt="Grote Markt and the cathedral, Antwerp">
</p>
<p align="center"><sub>Toulouse, Paris with the sun study, Annecy, Antwerp</sub></p>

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

The GLB also opens in Blender, Godot, Unity (glTFast) or any glTF viewer, and the PLY in CloudCompare or MeshLab. By default it is packed for the browser: compressed positions and one object for the whole city. For a game engine, add `--game`: a plain glTF any importer reads (Unreal included), each building in its own object to select, hide or script, and a `.collision.glb` next to it to use as a collider. It costs a heavier file and more draw calls, which is why it is not the default.

## How it works

The address is geocoded, and the LiDAR points of the square are downloaded piece by piece (Cloud Optimized Point Clouds, read with HTTP range requests), then colored with the aerial photo. For the mesh, the highest point of every 50 cm cell makes one continuous surface for the ground, and every building with an outline is built as a solid of its own: its roof is triangulated exactly inside the outline, courtyards included, each point on the roof plane found in the LiDAR around it, with a sharp ridge where two planes meet; its walls stand straight along the outline up to the roof edge, and a near-vertical drop inside the roof becomes a wall. The facades are generated (floors, windows with their shutters, curtains, balconies and flower boxes drawn window by window, shop fronts with their signs and awnings, weathering) and tinted with the building's own color, and the trees found in the LiDAR come back as model trees. Each building also gets the yearly sunlight on its roof and, where the country publishes them, its sale prices, construction year and energy label, kept as data for the viewer, so a game engine imports the bare scene. Above a 500 m radius, the scene is built tile by tile, with a light version of each tile for the distance.

The code follows those steps, one folder each:

| Folder | What it holds |
|---|---|
| `src/main.rs` | the command-line options |
| `src/run/` | the run itself: one piece or tile by tile, each part step by step, progress bars, final summary, file names |
| `src/country/` | the `Country` trait, then one folder per country with everything about it (its sources, its coordinate system in `grid.rs`, its test answers in `fixtures/`), and `shared/` for what several countries use: OpenStreetMap, WMS, elevation services, datum shifts |
| `src/lidar/` | LiDAR points: COPC reading, stand-in points where there is no survey, point colors |
| `src/buildings/` | building outlines and what is known about them: facades, sale prices, records |
| `src/relief/` | the 50 cm surface: cleanup, roof planes and materials, trees, sunlight on roofs |
| `src/mesh/` | the mesh: ground, walls, roofs, props, overlays, landscape |
| `src/export/` | GLB (`glb/`) and PLY files |
| `src/geo/`, `src/net/` | squares, rings and grids; HTTP with retries, byte ranges and the download cache |

## Countries

What each country gives today:

| | France (`fr`) | Switzerland (`ch`) | Belgium (`be`) | Netherlands (`nl`) | Poland (`pl`) |
|---|---|---|---|---|---|
| Shapes from LiDAR | most of mainland France | the west so far (flown since 2024) | Flanders, from the LiDAR surface and terrain models at 1 m (flown 2013-2015) | the whole country, from the AHN surface and terrain models at 50 cm | the whole country, from the LiDAR surface model sheets at 50 cm in cities and 1 m elsewhere, the newest sheet first |
| Where there is no LiDAR yet | stand-in points: terrain, recorded building heights, flat roofs | the same | Brussels and Wallonia are not covered yet | | |
| Photo, facades, trees, water, street names, tram and train | yes | yes | yes, one facade color for all | yes, one facade color for all | yes, one facade color for all |
| Roof textures, night, winter, solar potential | yes | yes | yes | yes | yes |
| Prices | yes | no | no | no | no |
| Age | yes | yes | no | yes | no |
| Energy | yes | no | no | no | no |
| Photos of the past (`--history`, viewer: Time travel) | 1950-1965, 1965-1980, 1980-1995 | 1946 | no | no | no |

The sources behind it:

| | France (`fr`) | Switzerland (`ch`) | Belgium (`be`) | Netherlands (`nl`) | Poland (`pl`) |
|---|---|---|---|---|---|
| Geocoder | [Géoplateforme](https://geoservices.ign.fr/documentation/services/services-geoplateforme/geocodage) | [geo.admin.ch search](https://api3.geo.admin.ch/services/sdiservices.html#search) | Digitaal Vlaanderen geolocation | PDOK Locatieserver | GUGiK address service (UUG, national address register) |
| LiDAR | [LiDAR HD](https://geoservices.ign.fr/lidarhd) (IGN) | [swissSURFACE3D](https://www.swisstopo.admin.ch/en/height-model-swisssurface3d) (swisstopo) | DHMV II surface model, 1 m (Digitaal Vlaanderen) | AHN surface model, 50 cm (PDOK) | NMPT surface model sheets, 50 cm to 1 m (GUGiK) |
| Aerial photo | [BD ORTHO](https://geoservices.ign.fr/bdortho), 20 cm | [SWISSIMAGE](https://www.swisstopo.admin.ch/en/orthoimage-swissimage-10), 10 cm | Flemish winter orthophoto mosaic (Digitaal Vlaanderen) | Beeldmateriaal Nederland orthophoto, about 8 cm (PDOK) | High resolution orthophoto, about 25 cm in cities (GUGiK) |
| Terrain model | [RGE ALTI](https://geoservices.ign.fr/rgealti), 1 m | [swissALTI3D](https://www.swisstopo.admin.ch/en/height-model-swissalti3d), 2 m | DHMV II terrain model, 1 m | AHN terrain model, 50 cm | NMT terrain model, 1 m (GUGiK) |
| Buildings, streets, water, woods, railways | [BD TOPO](https://geoservices.ign.fr/bdtopo) | [OpenStreetMap](https://www.openstreetmap.org), through Overpass | OpenStreetMap, through Overpass | OpenStreetMap, through Overpass | OpenStreetMap, through Overpass |
| Property sales | [DVF](https://explore.data.gouv.fr/fr/immobilier) (DGFiP, geolocated by Etalab) | | | | |
| Construction years, energy labels | [BDNB](https://bdnb.io) (CSTB), BD TOPO when it lacks a year | Construction years from the [federal building register](https://www.housing-stat.ch) (RegBL, Federal Statistical Office) | | Construction years from the BAG (Kadaster, through PDOK) | |
| Photos of the past | IGN historical orthophotos | SWISSIMAGE HIST 1946 (swisstopo) | | | |
| Credit | "IGN", Licence Ouverte 2.0 | "swisstopo"; "Federal Statistical Office RegBL"; "OpenStreetMap contributors", Open Database License | "Digitaal Vlaanderen"; "OpenStreetMap contributors", Open Database License | "PDOK: AHN, Beeldmateriaal Nederland, Kadaster BAG"; "OpenStreetMap contributors", Open Database License | "GUGiK"; "OpenStreetMap contributors", Open Database License |

```sh
openscape --country ch "Place du Molard, Genève"
openscape --country be "Grote Markt 1, Antwerpen"
openscape --country nl "Dam 1 Amsterdam"
openscape --country pl "Kraków, Rynek Główny 1"
```

In Flanders the LiDAR point cloud is only published as LAZ tiles through a download portal, not in a cloud-optimized format, so the shapes come from the surface and terrain models derived from it, read at 1 m through the Flemish elevation service (WCS): roofs follow a 1 m grid, and since those models hold no point on the walls, facades share one color. Wallonia publishes its 2021-2022 point cloud on request only and its elevation models as rendered images, without the heights themselves, and Brussels is not covered by the Flemish sources: an address there is refused for now. The Netherlands take the same road with the national AHN: its point cloud comes as large LAZ tiles, but its surface and terrain models are served at 50 cm (WCS), so the roofs are twice as fine as in Flanders.

Poland goes the same way with the national GUGiK data. Its point clouds are LAZ sheets of about 200 MB, too heavy to fetch for one square. Its elevation service (WCS) does serve the terrain model, but it no longer answers for the surface model. The surface model therefore comes from its downloadable sheets: the sheet index (WFS) lists, year by year, the sheets that cover the square, and the newest ones are read first. Each sheet is text: about 35 MB at 1 m and 150 MB at 50 cm in cities, where a square often straddles two of them. The server slows each connection down, so every large sheet comes in 8 byte ranges at once and the sheets of one square come together: the first run on a Krakow square still downloads 300 MB and takes about 5 minutes for the heights; the sheets then stay in the cache. The Polish address service wants the city first and the Polish letters, as in "Kraków, Floriańska 10", and a loose match is refused rather than taken.

The credits land in the files. OpenStreetMap is read through the public Overpass server, which can be busy: each request is retried, and a run on the same place reuses the cache.

## Adding a country

A country is one folder in `src/country/`, found when the project builds: nothing else to edit, the `--country` option, its aliases and the error message listing the countries all come from the folders.

1. Create `src/country/<name>/mod.rs` with a type implementing the `Country` trait (code, English name, aliases, time zone, coordinate system, credit, then the sources: address search, LiDAR or surface model, aerial photo, terrain, buildings, water, vegetation, streets, railways; sales, past photos and building records are optional).
2. Add `pub fn country() -> Box<dyn Country>` returning it.
3. Put the national projection in `grid.rs` next to it, and the saved answers its tests read in `fixtures/`.

`netherlands/` is the shortest example to copy: a surface and a terrain model served by a WCS (`shared/elevation.rs`), a WMS photo (`shared/wms.rs`), OpenStreetMap outlines (`shared/osm.rs`). The scene records the country's time zone, which the viewer's sun study uses.

## Limits

- Walls get generated windows, not their real ones: one per bay of 3 to 4 m, wider on houses of two floors or less, each window drawn with its own shutters, curtains or balcony out of four styles per kind of building. `--no-windows` leaves bare walls instead.
- Trees are models, not their real shape: close trees in a row can merge into one.
- A building stands on its recorded outline: whatever rises within 1.5 m outside it (overhangs, an outline set back from the facade) is levelled to the ground. Objects without an outline (market stalls, kiosks, sheds missing from the map) stay as raised ground, with rougher edges, and a step between two roof levels inside one outline follows the 50 cm grid.
- The roof lean on the aerial photo is measured once for the whole square (once per tile with `--tiles`): where the photo is stitched from two flights, part of the roofs keep a small offset.
- Time travel does not rebuild the past in 3D: it lays the old aerial photo flat on the bare ground, without today's buildings and trees, and Today brings the scene back as it was.
- With `--game`, roofs and walls go to the building whose outline holds or nearly touches them: on terraced houses, a shared wall can land in the neighbor's object.
- Solar figures are for a clear-sky year: they compare roofs rather than promise a yield.
- Belgium covers Flanders only, with 2013-2015 shapes on a 1 m grid; in Belgium, the Netherlands and Poland the shapes come from surface models, so facades share one color and tall objects on squares (stalls, umbrellas) can come back as trees.
- In one piece, large squares get heavy fast: about 1.4 million points for `--radius 100` in a city center, 12 million for `--radius 300`. With `--tiles` only one tile is held at a time.

## License

The code is dual-licensed under the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option, as is usual for Rust projects. Unless you say otherwise, any contribution you submit is dual-licensed the same way, with no additional terms.

The scenes it writes carry the credit their data asks for (see [Countries](#countries)) in the GLB `asset.copyright` field and the PLY header.

## Options

| Option | Default | What it does |
|---|---|---|
| `<address>` | | Address or place to center the scene on |
| `--country <code>` | `fr` | Country whose open data to use: `fr`, `ch`, `be` or `nl` |
| `--radius <meters>` | `100` | Half the side of the square kept around the address |
| `-o`, `--output <file>` | `res/<address>.ply` | Point cloud to write; the GLB mesh goes next to it |
| `--night` | | Night scene: dark streets and roofs, some windows lit, lamp posts glowing |
| `--winter` | | Winter scene: snow on the ground, roofs and trees (can go with `--night`) |
| `--no-horizon` | | Leave out the low-detail landscape around the scene |
| `--tiles` | on above a 500 m radius | Build and write the scene tile by tile, with a `scene.json` the viewer loads progressively |
| `--tile-size <meters>` | `200` | Side of a tile, a multiple of 10 |
| `--roof-textures` | | Cover every roof with a clean texture of its material instead of the aerial photo (steep slopes, which the photo cannot show, always get it) |
| `--history` | | Also keep the aerial photos of the past and the bare ground under the buildings, for the viewer's Time travel (France and Switzerland) |
| `--game` | | Export for game engines: a plain glTF without the compression extensions, objects at scale 1, each building in its own object (`building <n>`, the n-th of the `buildings` extras), and `<name>.collision.glb`, a light mesh of the ground and buildings to use as a collider |
| `--no-windows` | | Bare walls: facades keep their material and color but lose their windows, doors and shop fronts |
| `--no-cache` | | Download everything again instead of reusing the cache (`$OPENSCAPE_CACHE`, or `openscape` in the user cache folder) |
| `-h`, `--help` / `-V`, `--version` | | Show the help or the version |
