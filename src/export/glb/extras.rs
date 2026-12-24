use crate::mesh::Mesh;
use serde_json::{Value, json};

pub fn scene_extras(mesh: &Mesh, eras: &[(String, usize)]) -> Value {
    let centimeters = |value: f32| (value * 100.0).round() / 100.0;
    json!({
        "night": mesh.night,
        "winter": mesh.winter,
        "country": mesh.provenance.country,
        "time_zone": mesh.provenance.time_zone,
        "coordinates": mesh.provenance.coordinates,
        "origin": [mesh.origin[0], mesh.origin[1]],
        "lowest": mesh.origin[2],
        "latitude": mesh.latitude,
        "longitude": mesh.longitude,
        "bare": mesh.bare.as_ref().map(|bare| json!({
            "west": bare.west,
            "east": bare.east,
            "south": bare.south,
            "north": bare.north,
            "columns": bare.columns,
            "heights": bare.heights,
        })),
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
