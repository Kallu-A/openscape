# openscape

Type an address, get a textured 3D scene of the place, in Rust, from open data only: the airborne laser scan for the shapes, the aerial photo for the colors, the building database for the facades. It covers France, from IGN data, and Switzerland, from swisstopo and OpenStreetMap data; each country's sources plug in behind one trait (see [Countries](#countries)).

```sh
openscape "place du capitole toulouse" --radius 100
openscape "place du capitole toulouse" --radius 100 --night
openscape "place du capitole toulouse" --radius 100 --winter
openscape "place du capitole toulouse" --radius 1000 --tiles
openscape "place du capitole toulouse" --roof-textures
```

| Option | Default | What it does |
|---|---|---|
| `<address>` | | Address or place to center the scene on |
| `--country <code>` | `fr` | Country whose open data to use: `fr` or `ch` (see [Countries](#countries)) |
| `--radius <meters>` | `100` | Half the side of the square kept around the address |
| `-o`, `--output <file>` | `res/<address>.ply` | Point cloud to write; the GLB mesh goes next to it |
| `--night` | | Night scene: dark streets and roofs, some windows lit, lamp posts glowing |
| `--winter` | | Winter scene: snow on the ground, roofs and trees |
| `--no-horizon` | | Leave out the low-detail landscape around the scene |
| `--tiles` | on above a 500 m radius | Build and write the scene tile by tile, with a `scene.json` the viewer loads progressively |
| `--tile-size <meters>` | `200` | Side of a tile, a multiple of 10 |
| `--roof-textures` | | Cover the roofs with a clean texture of their material instead of the aerial photo |
| `--history` | | Also keep the aerial photos of the past, for the viewer's Time travel (France) |
| `--no-cache` | | Download everything again instead of reusing what earlier runs kept |
| `-h`, `--help` / `-V`, `--version` | | Show the help or the version |

`--country` picks the country whose data sources to use (`fr`, the default, or `ch`); `--night` and `--winter` can go together; `--no-horizon` leaves out the landscape around (otherwise it comes as its own `landscape` object in the GLB, which Blender, Godot or Unity list apart, so it can be hidden or deleted after import, and the viewer's Landscape button hides it); `--tiles` builds and writes the scene tile by tile (200 m, or `--tile-size`, a multiple of 10 m) plus a `scene.json` the viewer loads progressively, instead of one GLB: only one tile is in memory at a time, so large radiuses fit; above a 500 m radius it is chosen on its own, since one piece would not fit in memory. Next to each tile comes a light version, `tile_<column>_<row>.rough.glb`, the relief every 2 m under the photo at 1 m per pixel: the viewer shows all of them first, then swaps in the detailed tiles within 700 m of where you look, more as you move. Each tile is measured with 50 m of the scene around it, so roofs and trees across its edge come out whole and the same on both sides, then keeps only its own cells, buildings, trees and points: the tiles meet without gap or overlap.

`--roof-textures` covers the roofs with a clean texture of their material instead of the blurry aerial photo: each building's roof is read as clay tiles, slate, zinc or metal, a flat roof or a green roof from its median color on the photo and its slope, and gets that pattern, tinted with its own color, rows running across the slope. Without it the roofs keep the photo; the material is told in the building details either way.

In France, each run also reads the property sales of the last five years from the public records ([DVF](https://explore.data.gouv.fr/fr/immobilier), geolocated by Etalab) for the municipalities or arrondissements the square touches, once for the whole square even when it is built in tiles: every outright sale of homes (flats and houses, without a shop in the lot) gives a price per m² of living space, kept between 500 and 30,000 €/m², and goes to the building it stands in, or the nearest one within 15 m. Each building gets the median price of its sales, how many there were and over which years; the viewer's Prices button colors the buildings by it. Other countries have no such records yet, and the layer stays empty there.

In France, each run also reads the national building database ([BDNB](https://bdnb.io), CSTB, open access API, 10 rows a call and 120 calls a minute, so a 1 km square takes about a hundred calls, kept in the cache; when it answers 429, too many calls, the records are not asked again for 20 s: the parts made meanwhile go without them, and the next ones try again): for every building group it gives the year of construction, the energy label (DPE, A to G) when an audit was filed, and the materials of the walls and the roof. Each building takes the record of the group its center, or failing that a point near one of its corners, lies in. When the BDNB has no year for a building, its date of appearance in BD TOPO, read with the outlines, stands in. The viewer's Age and Energy buttons color the buildings by them.

`--history` also keeps the aerial photos of the past (France: IGN's 1950-1965, 1965-1980 and 1980-1995 mosaics, at 0.5 m a pixel), stored in the GLB as extra textures; the viewer's Time travel button lays them on today's relief and buildings. Where a period has no coverage the photo comes blank and is left out.

Each run also works out the solar potential of the roofs: every square meter of roof gets the energy of a clear-sky year, from its slope and orientation (the planes fitted on the LiDAR), the path of the sun at that latitude (every half hour of a typical day of each month) and the shade of the buildings, trees and relief around (a ray toward the sun across the heights of the scene). 100% is a roof facing the midday sun at 35° with nothing around, about 2,100 kWh/m² a year in France under a clear sky; real years, with their clouds, bring about two thirds to three quarters of that, so the figures compare roofs rather than promise a yield.

Before starting, the run says the size of the square, about how many LiDAR points it holds and how many tiles it makes. One bar then fills up for the whole run, telling the step at work, the share done and about how long is left: each step weighs its usual share of the time (the LiDAR download about a third, the photo and the relief a fifth each...), and the time left comes from the pace so far, so it gets sharper as the run goes, after the first tile or two with tiles. Each step done is listed with `ok` and its duration (with tiles, only the count of tiles done). Warnings show once, prefixed with `!`. The run ends with a recap:

```text
Done

  Place      Place du Capitole 31000 Toulouse (43.6044, 1.4430)
  Square     200 x 200 m around Lambert-93 (EPSG:2154) 574326, 6279706
  Points     1,402,331: ground 41%, buildings 38%, vegetation 12%
  Buildings  214
  Around     18 named streets, 1 railway, 0 water surfaces, 52 trees, 12 lamp posts
  Downloads  64.2 MB downloaded, 12.3 MB reused from the cache
  Time       1 min 42 s

  Files
    res/place-du-capitole-31000-toulouse.ply    38.2 MB  points, for point cloud tools
    res/place-du-capitole-31000-toulouse.glb    24.9 MB  mesh, for the viewer and game engines
```

Steps and warnings go to the error stream and the recap to the standard output, so `openscape ... > recap.txt` keeps only the recap.

Downloads are kept on disk and reused by the next runs on the same place (`$OPENSCAPE_CACHE`, or `openscape` in the user cache folder: `~/.cache` on Linux and macOS, `%LOCALAPPDATA%` on Windows); `--no-cache` downloads everything again. Delete the folder to free the space.

Two files land in `res/` (or wherever `-o` says):

- `place-du-capitole-31000-toulouse.ply`: the LiDAR points themselves, colored, for point cloud tools.
- `place-du-capitole-31000-toulouse.glb`: a continuous mesh for the web and game engines, the aerial photo on roofs and ground, generated facades on the walls, model trees, on a plinth.

The scene comes from the airborne laser scan of France ([LiDAR HD](https://geoservices.ign.fr/lidarhd), 10 to 50 points per square meter), colored with the aerial photo ([BD ORTHO](https://geoservices.ign.fr/bdortho), 20 cm per pixel). All are published by IGN under the Licence Ouverte 2.0: free to use, share and sell, as long as you credit "IGN".

## How it works

1. The address becomes Lambert-93 coordinates through the [Géoplateforme geocoder](https://geoservices.ign.fr/documentation/services/services-geoplateforme/geocodage).
2. The LiDAR HD tile index (WFS `IGNF_LIDAR-HD_METADONNEE:metadata`) gives the 1 km tile(s) under the square.
3. Tiles are Cloud Optimized Point Clouds (COPC): only the parts of the file inside the square are downloaded, with HTTP range requests, a few MB instead of the whole 250 MB tile.
4. The aerial photo of the same square comes from the Géoplateforme WMS, in tiles of at most 4000 px stitched together so it stays at 20 cm per pixel up to 2.4 km across, and the outlines of its buildings and of its water surfaces from the BD TOPO WFS. Its dark shadows are lifted without making their color stronger (shadows lit by the sky are bluish), so streets in the shade do not turn black; sunny surfaces barely change.
5. The aerial photo is not taken straight down everywhere: building tops lean a little away from where the plane was. The lean is measured by sliding the roof edges found in the LiDAR over the edges seen on the photo, and kept where they match best.
6. Each point the photo sees, the highest one at its place once the lean is applied, takes the color of its pixel. Since the plane looked a little sideways, the photo also shows the walls facing it, and their points get their real color too. Points the photo cannot see, the other walls and the ground under trees, get a color from their LiDAR class: for walls, the median color the photo shows on the walls of the same building, found with the [BD TOPO](https://geoservices.ign.fr/bdtopo) building outlines (windows and shutters weigh little), or of all the walls in the square when the photo shows too little of that building; so brick next to stone, building by building; shaded by the way the wall faces the sun. Noise and artefact points are dropped.
7. The scene is centered on the address, lowest point at zero, in meters, and written as a binary PLY (Z up) that states it has no face, so viewers draw points and do not join them.
8. For the GLB, the highest point of every 50 cm cell, trees left aside, becomes a vertex of one continuous surface, holes filled from their neighbors: the laser goes through the leaves, so the ground under the trees is real. On the roadway of every known street (its width plus 1.5 m on each side for parking), a block of unclassified LiDAR points 0.4 to 3.5 m high, 3 to 30 m² and at most 8 m long, about as wide as it is full (cars, vans, buses caught by the plane), is flattened to the road around it; nothing is flattened off the streets, and the PLY keeps the points. Outside the buildings, anything short in every direction (lamp posts, poles, signs, under 1.5 m across) is shaved off, so it does not rise as a spike; garden walls, thin but long one way, stay. Each pole shaved off that stood 3 to 14 m high, at least 3 m from the next one, comes back as a clean lamp post, a dark mast and a light head. Where the LiDAR roof and the BD TOPO outline disagree, the roof is cut back onto the outline: a high cell just outside it drops to the street next to it, a low cell just inside it rises to the roof around it. Inside each outline, roof planes are found in those cells (RANSAC, then a least-squares fit); each plane only covers the connected patch of roof it fits, grown cell by cell, so it never reaches across the building onto another slope. Cells on a patch move onto its plane, cells next to one join it when within 40 cm, and the rest are smoothed with the median of their 3 x 3 neighbors: slopes come out flat and ridges straight, larger dormers stay. A small cluster (up to 4 m²) rising 0.8 to 5 m above all its neighbors on the roof is melted into it (dormers, roof windows, vents, air conditioners); only the compact ones (0.5 to 2 m², at most 2 m long) standing at least 1.2 m high come back as clean brick chimney blocks, at most 2.5 m tall, the tallest first and at most one for every 40 m² of roof. A step inside one roof, away from its outline, only rises as a zinc wall when it is over 3 m high; a smaller one is a join between two roof planes and stays a smooth slope. Each BD TOPO water surface at ground level lies flat at its own level (a low percentile of the LiDAR heights on it), except under bridges (LiDAR class 17), and is tinted a little blue. Every vertex closer than 1.1 m to a BD TOPO building outline moves onto it (onto its corner when within 35 cm), keeping its height: roof and street vertices meet on the outline, so walls stand straight on it instead of in 50 cm steps. The surface is textured with the aerial photo, lean corrected, and darkened where the relief around closes in on it (looking 8 m away in 8 directions): at the foot of walls, in narrow streets and courtyards. Walls never take the aerial photo: even facing the plane, it shows them as a strip a few pixels high that stretches into vertical streaks. Walls get a generated facade texture, repeated at real scale (2.6 to 3.4 m bays, stretched a little on each wall so that it holds a whole number of them: no window is ever cut at a corner, and a wall shorter than 1.8 m stays blind; a floor the roof cuts short becomes a plain band under the cornice instead of halved windows): windows one row per floor (floor height from the BD TOPO number of floors and height) for flats, houses and offices, and for buildings the BD TOPO knows nothing about, with framed dark glass and a sill so they still read from afar, and, drawn from the building's position so that each run gives the same town, its own window size, bay width, shutters in one of three colors or none, railings on some buildings of four floors or more, and a slightly lighter or darker tint; on the ground floor, cut at the first floor so the street level gets its own pattern, shop windows under a sign band for shops and buildings of four floors or more, otherwise an arched door every four bays between windows; at the top of the street facade a light cornice, and for buildings of four floors or more not in concrete, a zinc mansard with a dormer every other bay on the top floor; steps and dormers inside the roof are clad in zinc, party walls on the outline stay blind; a high window band for industrial, farm and sports buildings, tall pointed stone windows for churches and chapels, blind walls for towers, castles, sheds and light constructions, and for every wall that does not come down to the street or stands less than 4 m high (party walls above a lower neighbor, dormers, chimneys, steps between roofs, market stalls); with a brick, stone, concrete, wood or render pattern from the BD TOPO wall material. The texture is tinted with the color measured on the building, or the usual color of its wall material when the photo shows too little of it, shaded by the way the wall faces the sun (taken from its BD TOPO outline, so a whole facade gets one shade instead of 50 cm stripes) and darker toward the street. Each tree top found in the LiDAR (a local peak more than 3 m above the ground) becomes a model tree, a trunk and a round crown sized from its height but never reaching into the building next to it (a "tree" hugging a facade is dropped: balconies and climbing plants are often classed as vegetation), colored like its own top on the photo pulled toward a foliage green, dark underneath and lighter on top; some of the larger crowns are made of two or three overlapping lobes instead of one sphere; a pointed crown (few of its cells within 1.5 m of its top) becomes a darker cone, a conifer. The whole square stands on a dark plinth reaching 3 m below its lowest point, which closes the buildings cut at its edge. Where the ground or a roof is flat, with its photo mapping and its shading changing evenly, its cells are merged into one fan of large triangles around a center vertex; the fan keeps every vertex of its edge, so it meets its neighbors without cracks, and draws exactly what the 50 cm cells drew, with a fraction of the triangles. Materials are unlit: the photo already holds the sunlight. Y up, as glTF wants. Vertex colors (shading, tints, trees) are stored in linear light, as glTF wants, so shades show as dark as meant. The scene's `extras` say whether it is a night scene and list every BD TOPO building with its outline in scene meters (east, north), nature, usage, floors and height, its roof material, its solar figures and its property prices, every named street (BD TOPO road sections above ground, with their BAN name and roadway width) and every railway (with its nature: tramway, main line...) as a line, every water surface with its level, and where the scene lies in latitude and longitude, which the viewer uses; they are data only, nothing is drawn into the mesh, so a game engine imports the bare scene. To keep the file light, positions are stored as 16-bit integers scaled on the scene node (`KHR_mesh_quantization`, a few millimeters of precision), texture coordinates as 16-bit integers rescaled by `KHR_texture_transform`, colors as bytes, and every surface is cut into pieces of at most 65 535 vertices so indices fit in 16 bits; the aerial photo, JPEG at quality 80, is shared out among textures of at most 4096 px, the safe size for every GPU, each cropped to the triangles it covers. Around the scene, unless `--no-horizon`, a low-detail landscape stretches one radius further on every side (with `--radius 100`, 100 m more to the north, south, east and west, so a 400 m square in all): the RGE ALTI terrain under the aerial photo, both coarser than the scene and scaled to the landscape's size (terrain every 1 to 25 m, photo at 1 to 5 m per pixel), with a hole where the detailed scene stands and laid 50 cm lower so it never pokes through it. With `--night`, the GLB is written with a `-night` suffix (`place-du-capitole-31000-toulouse-night.glb`) so the day one stays; streets, roofs, walls and trees dim to dusk, about two windows in five glow warm, three shop windows in four glow a softer amber, and church windows all glow; lamp heads light up and each casts a warm pool of light on the street, 9 m across, where the ground mesh is kept fine enough to show it. With `--winter` (suffix `-winter`), snow covers the ground, roofs and landscape (the photo blended two thirds toward a bluish white, so streets and roof lines still show through), leafy trees go bare and grey with snow on their tops, and conifers keep their green under a white crest.

Where LiDAR HD does not cover the place yet, the scene is still built, from stand-in points: the ground every 50 cm at the height of the [RGE ALTI](https://geoservices.ign.fr/rgealti) 1 m terrain model (Géoplateforme WMS, 32-bit floats), every BD TOPO building raised to its BD TOPO height (or three meters a floor, six meters when nothing is known) with a flat roof, and trees sown about every 7 m in the BD TOPO woods (cones in conifer woods; hedges, vineyards and heath left bare). The rest of the chain runs unchanged on them, so the scene keeps its photo, facades, water and night mode, but roofs are flat, trees are placed rather than found, and the PLY holds these stand-in points.

No API key, no account. Everything after the download runs on your machine.

## Open the result

- The viewer of this repository: open `viewer/index.html` in a browser (it loads Three.js from a CDN, so it needs network access) and drop the GLB on it, or the tiles folder, or open them with the buttons; tiles load three at a time, the nearest to the view first. It shows the scene under a sky, by day, by night or in winter as the scene says (the button switches between day and night). The landscape around is tinted a little blue-grey and a thin light-blue line follows the edge of the detailed scene, so you see where the detail ends (the Detail edge button hides the line); there is no fog unless you switch on Haze, which only blurs the far edge of the landscape into the sky. Type an address to fly there, if it lies in the scene, with a red pin on it (the Géoplateforme geocoder answers). Click a street for its name and roadway width, outlined in yellow, or a railway for its nature; the Street names button also lays the names flat on the roadway. Railways are drawn as a dark track with two rails (the Rails button hides them), and water surfaces ripple and mirror the sky (the Water button shows the plain photo again). Flood raises a sheet of water to the level you pick, telling its altitude, to see which streets and ground floors it reaches. Prices colors every building with sales from blue (the cheapest tenth of the scene) to red (the dearest tenth), with the euros on the legend, and a click tells its median price per m², how many homes sold and when. Age colors every building by its period of construction (before 1850, 1850-1914, 1915-1945, 1946-1974, 1975-2000, since 2001), Energy by its energy label with the official colors from A to G, each with a legend that counts the buildings; a click adds the year, the label and the materials to the building details. Time travel offers a button per period of the past photos kept with `--history`, and Today to come back. At a period, the buildings put up after its end (year from the BDNB, or BD TOPO) are taken away, with their shadow, and clicks and walks go through to the ground: the viewer erases their footprint, lays the old photo on their ground and closes the side they leave bare on an older neighbour with a plain wall. Buildings pulled down since are in no open database and cannot come back: they only show flat on the photo; the same goes for floors added or roofs changed since. Solar colors every roof from blue to red by the sunlight it gets in a year, with a legend, and a click on a building tells the sunlight of its best part and its average, and how many square meters of its roof are well placed (at least 80% of the best possible there). Sun lights the scene for a day and an hour, from the real position of the sun at that place (in its local time): buildings and trees cast sharp shadows within 400 m of where you look, and walls turned away from the sun darken, to see where the shade falls. Copy link copies a link to the current view (`#view=` camera and target), which opens on that same view; it opens the scene too when the viewer is served with `?src=`. Screenshot saves the view as a PNG. Fly-over video flies the camera once around the place, like a drone, for 20 seconds and saves it as a WebM video, ready to share. Press M (the M key of your own keyboard layout) to measure: click two points to read their distance, how far apart they are across and their difference in height. Drag to turn, scroll to zoom, click a building to see its BD TOPO nature, usage, floors and height, outlined in yellow. Press F to walk the streets at eye height, starting in the street nearest the center: W A S D or the arrows (the same keys on an AZERTY keyboard), Shift to run, the mouse to look around, Esc to stop; you follow the ground and slide along the walls instead of walking through them. Clicking and walking stay quick on large scenes thanks to a bounding volume hierarchy built on load ([three-mesh-bvh](https://github.com/gkjohnson/three-mesh-bvh)). To open a GLB by its address instead, serve the repository folder (`python -m http.server`) and go to `viewer/index.html?src=../res/<file>.glb`, or `?src=../res/<folder>.tiles/scene.json` for tiles.
- [Blender](https://www.blender.org/) 4 or later: File > Import > Stanford PLY, then show the points with a Geometry Nodes "Mesh to Points" and the `Col` attribute as color.
- [CloudCompare](https://www.cloudcompare.org/) or [MeshLab](https://www.meshlab.net/): open the file directly. Every point carries a normal, so the lighting shows the shapes; turn lighting off to see the plain photo colors.
- Viewers made for meshes only may join the points into triangles: use one of the above for the PLY, and open the GLB anywhere else.
- The GLB opens in any glTF viewer, in Blender (File > Import > glTF 2.0), Godot, Unity (glTFast), Unreal or Three.js.

## Requirements

Only two things: [Rust](https://www.rust-lang.org/tools/install) 1.95 or later, and an internet connection to reach the open data services (`data.geopf.fr` for France). No API key, no account, no GIS software, no database.

```sh
git clone https://github.com/Kallu-A/openscape
cd openscape
cargo run --release -- "place du capitole toulouse"
```

Build with `--release`: the debug build is many times slower on the roof fitting and the photo work. The release build is linked whole (`lto`, one codegen unit), so it takes a minute longer to compile and runs faster. For the full detail the place should be covered by LiDAR HD, most of mainland France by now (see the [LiDAR HD page](https://geoservices.ign.fr/lidarhd)); elsewhere the scene falls back to the terrain model and BD TOPO heights. The viewer only needs a recent browser with WebGL 2.

## Troubleshooting

- **`no French address matches`**: the geocoder found nothing. Add the town or the postcode, or name a place ("mairie de Vannes").
- **`LiDAR HD does not cover this place yet`**: not an error; the scene is built from the terrain model and BD TOPO heights, with flat roofs. Check the coverage map, it grows every few months.
- **`failed to lookup address information`, `temporary failure in name resolution`, a connection refused or timed out**: the machine cannot reach the data services at all (no internet, DNS down, a VPN or proxy in the way); `ping data.geopf.fr` tells. Each request is retried four times first; run again once the connection is back, what was already downloaded is kept in the cache.
- **An HTTP 429 or 5xx error**: the IGN services are busy or down. Each request is retried four times with a growing pause; if it still fails, try again later (the [Géoplateforme status page](https://geoservices.ign.fr/actualites) announces outages).
- **`no building outlines`, `no water outlines`, `no street names`, `no railways`, `no landscape around`**: that one source did not answer; the scene is still written without it.
- **A run keeps failing the same way after a service hiccup, or the data was updated since**: add `--no-cache`, or delete the cache folder; error answers are never kept, but a strange one could be.
- **The run is slow or runs out of memory**: in one piece, points and photo grow with the square of the radius (about 1.4 million points for `--radius 100` in a city center, 12 million for `--radius 300`). Use `--tiles`, which holds one tile at a time whatever the radius, and build with `--release`.
- **The GLB is too heavy for the viewer**: use `--tiles`, which writes 200 m tiles the viewer loads one after the other, nearest first.
- **The viewer stays empty**: it loads Three.js from a CDN, so it needs network access; open the browser console (F12) for the error. For `?src=`, serve the folder with `python -m http.server`, since browsers refuse to load local files from a page opened as `file://`.
- **Another glTF viewer refuses the GLB**: it must support `KHR_mesh_quantization`, `KHR_texture_transform` and `KHR_materials_unlit`, as Three.js, Blender, Godot and glTFast do.

## Layout

```text
src/main.rs           command line, the steps from address to files, in one piece or tile by tile
src/country/mod.rs    the Country trait every country's data sources implement, and the list of countries
src/country/france.rs France: IGN geocoder, LiDAR HD, BD ORTHO, RGE ALTI and BD TOPO, read into the generic model
src/country/switzerland.rs Switzerland: swisstopo search, swissSURFACE3D, SWISSIMAGE and swissALTI3D, buildings from OpenStreetMap
src/country/swiss_grid.rs  GPS (WGS84) to Swiss LV95 coordinates and back, swisstopo's rigorous formulas
src/country/osm.rs    OpenStreetMap through Overpass: buildings, water, woods, streets and railways, for any country
src/country/wms.rs    maps asked piece by piece from a WMS service (aerial photos, terrain)
src/country/testland.rs a made-up country with a few buildings, a tree and a pond, for the end-to-end tests
src/building.rs       the generic building: outline, kind, floors, height, wall material
src/http.rs           HTTP requests retried while a service is busy, through the cache
src/cache.rs          downloads kept on disk for the next runs
src/progress.rs       what the run shows: steps, tile bar, warnings, final recap
src/geometry.rs       rings: bounds, point in polygon, repeatable noise
src/range_reader.rs   reads a remote file piece by piece with HTTP range requests
src/scene.rs          LiDAR points inside the square, colored with the photo or by class
src/photo.rs          aerial photo: color under a point, lifted shadows, snow, sunlight on a wall
src/stand_in.rs       stand-in points where LiDAR is missing: terrain, recorded building heights, woods
src/grid.rs           height grids: highest point, ground level, holes filled
src/relief/mod.rs     the relief of the square: surfaces, buildings, water, colors seen on the photo
src/relief/cleanup.rs lamp posts shaved off, roofs cut back onto their outlines
src/relief/lean.rs    how much roofs lean on the aerial photo
src/roofs.rs          roof planes patch by patch inside each building outline, chimney stacks
src/mesh/mod.rs       the mesh and its build, from the relief to the GLB contents
src/mesh/ground.rs    ground and roofs: shading, flat patches merged, plinth
src/mesh/walls.rs     walls cut into shop or door level, floors, cornice and mansard
src/mesh/props.rs     trees, chimney blocks, lamp posts
src/mesh/horizon.rs   the low-detail landscape around
src/mesh/rough.rs     the light version of a tile, for the distance
src/mesh/overlays.rs  what the viewer lays over the scene: street names, railways, water surfaces
src/mesh/roof_covers.rs roofs covered with their material texture (--roof-textures)

src/mesh/seasons.rs   night and winter
src/trees.rs          finds the trees: peaks of the high vegetation
src/outlines.rs       building outlines, to straighten the walls
src/facades.rs        facade style of each building and its generated texture
src/roofing.rs        roof material read from the photo and the slope, and its generated texture
src/solar.rs          sunlight a year on every square meter of roof, with the shade around
src/prices.rs         property sales placed on their building, median price per m²
src/records.rs        building records (year, energy label, materials) placed on their building
src/ply.rs            PLY export (points), written as they come
src/glb.rs            GLB export (mesh, photo embedded, building details for the viewer)
viewer/index.html     Three.js viewer: sky, day and night, tiles, walking, measuring, address search, building details
tests/fixtures/ign/   small real IGN answers (geocoder, BD TOPO buildings, roads and railways, RGE ALTI), to test the French adapter offline
tests/fixtures/dvf/   a small real extract of the DVF property sales of Lyon 2e, to test the prices offline
tests/fixtures/bdnb/  a small real BDNB answer from Lyon 2e, to test the building records offline
tests/fixtures/swisstopo/ and osm/  small real swisstopo and OpenStreetMap answers, to test the Swiss adapter offline
```

`cargo test` runs offline: the French adapter reads the recorded IGN answers, and the whole chain, from the address to the PLY, the GLB and the tiles, runs on Testland.

The LiDAR tiles and the photo tiles download in parallel, and the heavy steps (roof planes building by building, the photo lean, the ground shading, point colors, texture encoding) run on every core with [rayon](https://crates.io/crates/rayon), with the same result as on one core.

## Limits

- Walls get generic windows, not their real ones.
- Trees are models, not their real shape: close trees in a row can merge into one.
- Where a BD TOPO outline and the LiDAR roof edge disagree by more than a meter, the steps stay.
- The roof lean is measured once for the whole square (once per tile with `--tiles`). Where the aerial photo is stitched from two flights, part of the roofs keep a small offset, and with `--tiles` a roof across two tiles can show a small step in its photo at the tile edge.
- In one piece, large squares get heavy fast: about 1.4 million points for `--radius 100` in a city center, 12 million for `--radius 300`. With `--tiles` only one tile is held at a time.

## Countries

| `--country` | Data | LiDAR |
|---|---|---|
| `fr` (default) | IGN: Géoplateforme geocoder, LiDAR HD, BD ORTHO 20 cm, RGE ALTI, BD TOPO buildings, water, woods, roads and railways | LiDAR HD (COPC), most of mainland France; elsewhere stand-in points |
| `ch` | swisstopo: geo.admin.ch search, swissSURFACE3D, SWISSIMAGE 10 cm, swissALTI3D 2 m; OpenStreetMap for buildings, water, woods, streets and railways | swissSURFACE3D flown since 2024 comes as COPC (Geneva, Vaud and the west so far, the rest as swisstopo flies it again); elsewhere stand-in points on swissALTI3D, with OpenStreetMap heights |

```sh
openscape --country ch "Place du Molard, Genève"
```

What each country gives today:

| | France (`fr`) | Switzerland (`ch`) |
|---|---|---|
| LiDAR points | LiDAR HD, most of mainland France | swissSURFACE3D flown since 2024 (the west so far) |
| Where there is no LiDAR | stand-in points on RGE ALTI | stand-in points on swissALTI3D |
| Aerial photo | BD ORTHO, 20 cm | SWISSIMAGE, 10 cm |
| Terrain model | RGE ALTI | swissALTI3D, 2 m |
| Buildings, floors, heights, wall materials | BD TOPO | OpenStreetMap |
| Streets, water, woods, tram and train lines | BD TOPO | OpenStreetMap |
| Roof materials (`--roof-textures`), night, winter, solar potential | yes | yes |
| Property prices (viewer: Prices) | DVF, last five years | no |
| Construction years (viewer: Age, Time travel) | BDNB, BD TOPO when it lacks one | no |
| Energy labels (viewer: Energy) | BDNB (DPE) | no |
| Aerial photos of the past (`--history`, viewer: Time travel) | IGN: 1950-1965, 1965-1980, 1980-1995 | no |
| Viewer: walk, measure, flood, sun and shadows, fly-over video, screenshot | yes | yes |

Swiss data is free to use with the credit "swisstopo"; OpenStreetMap data is under the Open Database License, credited "OpenStreetMap contributors". Both land in the files. OpenStreetMap is read through the public Overpass server, which can be busy: each request is retried, and a run on the same place reuses the cache.

## Adding a country

Everything that depends on a country sits behind the `Country` trait in `src/country/mod.rs`: find an address, read the LiDAR points of a square (an empty list when there are none, and the scene falls back to the terrain model), fetch the aerial photo and the terrain model, and list the buildings, water surfaces, vegetation, named streets and railways, and, where the country publishes them, property sales, building records and aerial photos of the past; the place found for an address also gives its latitude and longitude, for the sun. The rest of the chain works in meters around the address and knows no country.

1. Write `src/country/<country>.rs` with a unit struct implementing `Country`. Work in the country's own projected coordinate system, in meters (such as Lambert-93 for France or LV95 for Switzerland), and say which one in `coordinates`. Two shared pieces help: `wms::Service` fetches aerial photos and terrain maps from a WMS service piece by piece, and `osm` reads buildings, water, woods, streets and railways from OpenStreetMap anywhere, given a function from GPS degrees to the country's meters (see `swiss_grid.rs`). LiDAR read as COPC works as is through `scene::read_points`.
2. Read the national building database into the generic `Building`: its `Kind` (home, shop, works, worship, monument, shed), floors, height and wall `Material`, keeping the source's own words in `nature` and `usage` for the viewer. Read vegetation into a `Cover` (trees, conifers, open ground).
3. Give the data credit the license asks for in `credit`; it lands in the GLB and PLY files.
4. Register the country by its code in `country::named`, so that `--country <code>` picks it.
5. In `viewer/index.html`, add the country's geocoder to `GEOCODERS`, under the same code, returning coordinates in the same system.

`src/country/france.rs` is the worked example.

## Ideas

- Collision mesh and lighter levels of detail for games.

## License

The code is dual-licensed under the [MIT License](LICENSE-MIT) or the [Apache License 2.0](LICENSE-APACHE), at your option, as is usual for Rust projects. Unless you say otherwise, any contribution you submit is dual-licensed the same way, with no additional terms.

The scenes it writes are made from IGN data (LiDAR HD, RGE ALTI, BD ORTHO, BD TOPO) published under the [Licence Ouverte 2.0](https://www.etalab.gouv.fr/licence-ouverte-open-licence/): you may use, share and sell them, as long as you credit "IGN" and the date of the data. The GLB files carry that credit in their `asset.copyright` field.
