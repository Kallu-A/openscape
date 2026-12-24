use super::LAMBERT_93;
use crate::geo::area::Area;
use crate::geo::geometry::Ring;
use crate::net::http::get;
use serde_json::Value;

const WFS: &str = "https://data.geopf.fr/wfs/ows";

pub fn features(
    layer: &str,
    properties: &str,
    count: Option<u32>,
    area: &Area,
) -> crate::Result<Vec<Value>> {
    let bbox = format!(
        "{},{},{},{},urn:ogc:def:crs:EPSG::2154",
        area.min_x, area.min_y, area.max_x, area.max_y
    );
    let count = count.map(|count| count.to_string());
    let mut query = vec![
        ("SERVICE", "WFS"),
        ("VERSION", "2.0.0"),
        ("REQUEST", "GetFeature"),
        ("TYPENAMES", layer),
        ("OUTPUTFORMAT", "application/json"),
        ("SRSNAME", LAMBERT_93),
        ("BBOX", bbox.as_str()),
        ("PROPERTYNAME", properties),
    ];
    if let Some(count) = &count {
        query.push(("COUNT", count.as_str()));
    }
    let mut body: Value = serde_json::from_slice(&get(WFS, &query)?)?;
    match body["features"].take() {
        Value::Array(features) => Ok(features),
        _ => Err(format!("unexpected answer from the {layer} layer").into()),
    }
}

pub fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

pub fn rings(geometry: &Value) -> Vec<Ring> {
    let polygons: Vec<&Value> = if geometry["type"] == "Polygon" {
        vec![&geometry["coordinates"]]
    } else {
        geometry["coordinates"]
            .as_array()
            .into_iter()
            .flatten()
            .collect()
    };
    polygons
        .into_iter()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(Value::as_array)
        .map(|ring| {
            ring.iter()
                .filter_map(|point| Some([point[0].as_f64()?, point[1].as_f64()?]))
                .collect()
        })
        .collect()
}
