use crate::building::Building;
use crate::country::{Country, Place, Street};
use crate::facades::{self, Look, Style};
use crate::http::get;
use crate::relief::Relief;
use crate::scene::Area;
use image::{ImageFormat, Rgb, RgbImage};
use rayon::prelude::*;
use serde_json::Value;
use std::collections::HashMap;

const SEARCH: &str = "https://api.panoramax.xyz/api/search";
const OPEN_LICENSES: [&str; 4] = ["etalab-2.0", "CC-BY-4.0", "CC0-1.0", "CC-BY-2.0"];
const METERS_PER_DEGREE: f64 = 111_320.0;
const MARGIN: f64 = 30.0;
const MOST_PICTURES: usize = 400;
const SPACING: f64 = 4.0;
const EYE_HEIGHT: f64 = 2.5;
const NEAREST: f64 = 4.0;
const FARTHEST: f64 = 20.0;
const FRONTAL: f64 = 0.82;
const USUAL_ROADWAY: f64 = 5.0;
const SIDEWALK: f64 = 2.5;
const SETTLE_REACH: f64 = 10.0;
const PHOTOS_PER_WALL: usize = 3;
const PIXELS_PER_METER: f64 = 16.0;
const LARGEST_TEXTURE: f64 = 1024.0;
const SHORTEST_WALL: f64 = 3.0;
const LOWEST_WALL: f64 = 2.5;
const ENOUGH_SEEN: f64 = 0.25;
const RAY_STEP: f64 = 0.5;
const WALL_CLEARANCE: f64 = 0.75;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Lens {
    Panorama,
    Flat { field_of_view: f64 },
}

pub struct StreetPhoto {
    pub position: [f64; 2],
    pub heading: f64,
    pub lens: Lens,
    pub image: RgbImage,
}

pub struct PhotoFacade {
    pub start: [f64; 2],
    pub end: [f64; 2],
    pub bottom: f64,
    pub top: f64,
    pub image: RgbImage,
}

struct Shot {
    position: [f64; 2],
    heading: f64,
    lens: Lens,
    taken: String,
    url: String,
}

pub fn fetch(country: &dyn Country, place: &Place, area: &Area) -> crate::Result<Vec<StreetPhoto>> {
    let across = METERS_PER_DEGREE * place.latitude.to_radians().cos();
    let bbox = format!(
        "{},{},{},{}",
        place.longitude + (area.min_x - MARGIN - place.x) / across,
        place.latitude + (area.min_y - MARGIN - place.y) / METERS_PER_DEGREE,
        place.longitude + (area.max_x + MARGIN - place.x) / across,
        place.latitude + (area.max_y + MARGIN - place.y) / METERS_PER_DEGREE,
    );
    let mut url = SEARCH.to_string();
    let mut query = vec![("bbox", bbox), ("limit", "100".to_string())];
    let mut shots = Vec::new();
    while shots.len() < 4 * MOST_PICTURES {
        let pairs: Vec<(&str, &str)> = query.iter().map(|(name, value)| (*name, value.as_str())).collect();
        let page: Value = serde_json::from_slice(&get(&url, &pairs)?)?;
        shots.extend(
            page["features"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|feature| shot_from(feature, &|latitude, longitude| country.project(latitude, longitude))),
        );
        let next = page["links"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|link| link["rel"] == "next")
            .and_then(|link| link["href"].as_str());
        match next {
            Some(next) => {
                url = next.to_string();
                query.clear();
            }
            None => break,
        }
    }
    let kept = spread(shots, area);
    kept.par_iter()
        .map(|shot| -> crate::Result<StreetPhoto> {
            let image = image::load_from_memory_with_format(&get(&shot.url, &[])?, ImageFormat::Jpeg)?.to_rgb8();
            Ok(StreetPhoto {
                position: shot.position,
                heading: shot.heading,
                lens: shot.lens,
                image,
            })
        })
        .collect()
}

fn shot_from(feature: &Value, project: &dyn Fn(f64, f64) -> [f64; 2]) -> Option<Shot> {
    let properties = &feature["properties"];
    let license = properties["license"].as_str()?;
    if !OPEN_LICENSES.contains(&license) {
        return None;
    }
    let field_of_view = properties["pers:interior_orientation"]["field_of_view"].as_f64()?;
    let lens = if field_of_view >= 359.0 {
        Lens::Panorama
    } else {
        Lens::Flat { field_of_view }
    };
    let coordinates = &feature["geometry"]["coordinates"];
    Some(Shot {
        position: project(coordinates[1].as_f64()?, coordinates[0].as_f64()?),
        heading: properties["view:azimuth"].as_f64()?,
        lens,
        taken: properties["datetime"].as_str().unwrap_or_default().to_string(),
        url: feature["assets"]["sd"]["href"].as_str()?.to_string(),
    })
}

fn spread(mut shots: Vec<Shot>, area: &Area) -> Vec<Shot> {
    shots.sort_by(|a, b| b.taken.cmp(&a.taken));
    let mut kept: Vec<Shot> = Vec::new();
    for shot in shots {
        let [x, y] = shot.position;
        let inside = (area.min_x - MARGIN..area.max_x + MARGIN).contains(&x)
            && (area.min_y - MARGIN..area.max_y + MARGIN).contains(&y);
        let crowded = kept.iter().any(|other| {
            (other.position[0] - x).hypot(other.position[1] - y) < SPACING
                && (other.lens == Lens::Panorama) == (shot.lens == Lens::Panorama)
        });
        if inside && !crowded && kept.len() < MOST_PICTURES {
            kept.push(shot);
        }
    }
    kept
}

pub fn facades(buildings: &[Building], relief: &Relief, photos: &[StreetPhoto]) -> Vec<PhotoFacade> {
    if photos.is_empty() {
        return Vec::new();
    }
    let mut tiles: HashMap<Look, RgbImage> = HashMap::new();
    let mut walls = Vec::new();
    for (index, building) in buildings.iter().enumerate() {
        let Some(ring) = building.rings.first() else {
            continue;
        };
        let style = Style::of(Some(building));
        tiles
            .entry(style.look)
            .or_insert_with(|| facades::texture(style.look, false));
        let turning = ring
            .windows(2)
            .map(|pair| pair[0][0] * pair[1][1] - pair[1][0] * pair[0][1])
            .sum::<f64>();
        let outward_sign = if turning >= 0.0 { 1.0 } else { -1.0 };
        for pair in ring.windows(2) {
            let (start, end) = (pair[0], pair[1]);
            let length = (end[0] - start[0]).hypot(end[1] - start[1]);
            if length >= SHORTEST_WALL {
                let along = [(end[0] - start[0]) / length, (end[1] - start[1]) / length];
                let outward = [outward_sign * along[1], -outward_sign * along[0]];
                walls.push((index, start, end, length, along, outward, style.look, style.bay_width, style.floor_height));
            }
        }
    }
    walls
        .par_iter()
        .filter_map(|&(index, start, end, length, along, outward, look, bay_width, floor_height)| {
            let at = |share: f64, offset: f64| {
                [
                    start[0] + along[0] * share * length + outward[0] * offset,
                    start[1] + along[1] * share * length + outward[1] * offset,
                ]
            };
            let shares: Vec<f64> = (0..=8).map(|step| step as f64 / 8.0).collect();
            let bottom = shares
                .iter()
                .map(|&share| at(share, 1.5))
                .map(|[x, y]| relief.surface.at(x, y))
                .filter(|height| !height.is_nan())
                .fold(f64::INFINITY, f64::min);
            let top = shares
                .iter()
                .map(|&share| at(share, -1.0))
                .map(|[x, y]| relief.surface.at(x, y))
                .filter(|height| !height.is_nan())
                .fold(f64::NEG_INFINITY, f64::max);
            let tall_enough = top - bottom >= LOWEST_WALL;
            if !tall_enough {
                return None;
            }
            let middle = at(0.5, 0.0);
            let mut candidates: Vec<(f64, &StreetPhoto)> = photos
                .iter()
                .filter_map(|photo| {
                    let offset = [photo.position[0] - start[0], photo.position[1] - start[1]];
                    let away = offset[0] * outward[0] + offset[1] * outward[1];
                    let beside = offset[0] * along[0] + offset[1] * along[1];
                    let facing = (NEAREST..FARTHEST).contains(&away) && (-5.0..length + 5.0).contains(&beside);
                    facing.then(|| ((away - 10.0).abs() + 0.3 * (beside - length / 2.0).abs(), photo))
                })
                .collect();
            candidates.sort_by(|a, b| a.0.total_cmp(&b.0));
            candidates.truncate(PHOTOS_PER_WALL);
            if candidates.is_empty() {
                return None;
            }
            let eyes: Vec<[f64; 3]> = candidates
                .iter()
                .map(|(_, photo)| {
                    let ground = relief.ground.at(photo.position[0], photo.position[1]);
                    let ground = if ground.is_nan() { bottom } else { ground };
                    [photo.position[0], photo.position[1], ground + EYE_HEIGHT]
                })
                .collect();
            let width = (length * PIXELS_PER_METER).clamp(8.0, LARGEST_TEXTURE) as u32;
            let height = ((top - bottom) * PIXELS_PER_METER).clamp(8.0, LARGEST_TEXTURE) as u32;
            let tile = &tiles[&look];
            let (bays, floors) = look.openings.tile();
            let tint = relief.facade_at(middle[0], middle[1]).map(|channel| channel / 255.0);
            let mut seen = 0usize;
            let image = RgbImage::from_fn(width, height, |column, row| {
                let share = (column as f64 + 0.5) / width as f64;
                let [x, y] = at(share, 0.05);
                let z = top - (row as f64 + 0.5) / height as f64 * (top - bottom);
                for ((_, photo), &eye) in candidates.iter().zip(&eyes) {
                    if frontal([x, y], [eye[0], eye[1]], outward)
                        && sees(relief, index, eye, [x, y, z])
                        && let Some(color) = color_at(photo, eye, [x, y, z])
                    {
                        seen += 1;
                        return color;
                    }
                }
                let u = (share * length / (bay_width * bays as f64)).rem_euclid(1.0);
                let v = ((z - bottom) / (floor_height * floors as f64)).rem_euclid(1.0);
                let pixel = tile.get_pixel(
                    ((u * tile.width() as f64) as u32).min(tile.width() - 1),
                    (((1.0 - v) * tile.height() as f64) as u32).min(tile.height() - 1),
                );
                Rgb([0, 1, 2].map(|k| (pixel[k] as f64 * tint[k]).round().clamp(0.0, 255.0) as u8))
            });
            let share_seen = seen as f64 / (width as f64 * height as f64);
            (share_seen >= ENOUGH_SEEN).then_some(PhotoFacade {
                start,
                end,
                bottom,
                top,
                image,
            })
        })
        .collect()
}

pub fn settle(photos: &mut [StreetPhoto], streets: &[Street]) {
    for photo in photos {
        let position = photo.position;
        let nearest = streets
            .iter()
            .flat_map(|street| {
                street
                    .line
                    .windows(2)
                    .map(move |pair| (closest(position, pair[0], pair[1]), street.width))
            })
            .map(|(foot, width)| {
                let distance = (position[0] - foot[0]).hypot(position[1] - foot[1]);
                (distance, foot, width.unwrap_or(USUAL_ROADWAY) / 2.0 + SIDEWALK)
            })
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((distance, foot, corridor)) = nearest
            && distance > corridor
            && distance <= SETTLE_REACH
        {
            let pull = corridor / distance;
            photo.position = [
                foot[0] + (position[0] - foot[0]) * pull,
                foot[1] + (position[1] - foot[1]) * pull,
            ];
        }
    }
}

fn closest(point: [f64; 2], from: [f64; 2], to: [f64; 2]) -> [f64; 2] {
    let along = [to[0] - from[0], to[1] - from[1]];
    let length = along[0] * along[0] + along[1] * along[1];
    let share = if length > 0.0 {
        (((point[0] - from[0]) * along[0] + (point[1] - from[1]) * along[1]) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    [from[0] + along[0] * share, from[1] + along[1] * share]
}

fn frontal(point: [f64; 2], eye: [f64; 2], outward: [f64; 2]) -> bool {
    let toward = [eye[0] - point[0], eye[1] - point[1]];
    let distance = toward[0].hypot(toward[1]);
    (NEAREST..FARTHEST).contains(&distance)
        && (toward[0] * outward[0] + toward[1] * outward[1]) / distance >= FRONTAL
}

fn sees(relief: &Relief, building: usize, eye: [f64; 3], point: [f64; 3]) -> bool {
    let across = (point[0] - eye[0]).hypot(point[1] - eye[1]);
    let steps = ((across - WALL_CLEARANCE) / RAY_STEP).floor().max(0.0) as usize;
    (1..=steps).all(|step| {
        let share = step as f64 * RAY_STEP / across;
        let [x, y, z] = [0, 1, 2].map(|k| eye[k] + (point[k] - eye[k]) * share);
        if relief.buildings.at(x, y) == building as f64 {
            return true;
        }
        let obstacle = relief.surface.at(x, y).max(relief.crowns.at(x, y));
        obstacle.is_nan() || obstacle < z + 0.2
    })
}

fn color_at(photo: &StreetPhoto, eye: [f64; 3], point: [f64; 3]) -> Option<Rgb<u8>> {
    let [column, row] = pixel_of(photo.lens, photo.heading, photo.image.dimensions(), eye, point)?;
    Some(*photo.image.get_pixel(column, row))
}

fn pixel_of(lens: Lens, heading: f64, (width, height): (u32, u32), eye: [f64; 3], point: [f64; 3]) -> Option<[u32; 2]> {
    let [east, north, up] = [0, 1, 2].map(|k| point[k] - eye[k]);
    let across = east.hypot(north);
    let turn = (east.atan2(north).to_degrees() - heading + 540.0).rem_euclid(360.0) - 180.0;
    let (x, y) = match lens {
        Lens::Panorama => (
            (turn / 360.0 + 0.5) * width as f64,
            (0.5 - up.atan2(across).to_degrees() / 180.0) * height as f64,
        ),
        Lens::Flat { field_of_view } => {
            let ahead = across * turn.to_radians().cos();
            if ahead <= 0.1 {
                return None;
            }
            let focal = width as f64 / 2.0 / (field_of_view.to_radians() / 2.0).tan();
            (
                width as f64 / 2.0 + focal * across * turn.to_radians().sin() / ahead,
                height as f64 / 2.0 - focal * up / ahead,
            )
        }
    };
    ((0.0..width as f64).contains(&x) && (0.0..height as f64).contains(&y)).then(|| [x as u32, y as u32])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_point_lands_where_the_panorama_or_the_photo_looks_at_it() {
        let size = (2048, 1024);
        let eye = [0.0, 0.0, 2.5];

        let north = pixel_of(Lens::Panorama, 0.0, size, eye, [0.0, 10.0, 2.5]).unwrap();
        let east = pixel_of(Lens::Panorama, 0.0, size, eye, [10.0, 0.0, 2.5]).unwrap();
        let high = pixel_of(Lens::Panorama, 90.0, size, eye, [10.0, 0.0, 12.5]).unwrap();
        let ahead = pixel_of(Lens::Flat { field_of_view: 90.0 }, 90.0, size, eye, [10.0, 0.0, 2.5]).unwrap();

        assert_eq!(north, [1024, 512]);
        assert_eq!(east, [1536, 512]);
        assert_eq!(high, [1024, 256]);
        assert_eq!(ahead, [1024, 512]);
        assert!(pixel_of(Lens::Flat { field_of_view: 90.0 }, 90.0, size, eye, [-10.0, 0.0, 2.5]).is_none());
    }

    #[test]
    fn a_wall_takes_only_pictures_taken_close_and_nearly_in_front_of_it() {
        let outward = [0.0, 1.0];

        assert!(frontal([0.0, 0.0], [0.0, 10.0], outward));
        assert!(frontal([0.0, 0.0], [5.0, 10.0], outward));
        assert!(!frontal([0.0, 0.0], [15.0, 10.0], outward));
        assert!(!frontal([0.0, 0.0], [0.0, 30.0], outward));
        assert!(!frontal([0.0, 0.0], [0.0, -10.0], outward));
    }

    #[test]
    fn a_camera_the_gps_put_inside_a_building_is_drawn_back_to_the_street() {
        let street = Street {
            name: "Rue du Test".to_string(),
            line: vec![[0.0, 0.0], [100.0, 0.0]],
            width: Some(6.0),
        };
        let photo = |y: f64| StreetPhoto {
            position: [50.0, y],
            heading: 0.0,
            lens: Lens::Panorama,
            image: RgbImage::new(2, 1),
        };
        let mut photos = [photo(8.0), photo(2.0), photo(30.0)];

        settle(&mut photos, &[street]);

        assert!((photos[0].position[1] - 5.5).abs() < 1e-9);
        assert!((photos[1].position[1] - 2.0).abs() < 1e-9);
        assert!((photos[2].position[1] - 30.0).abs() < 1e-9);
    }

    #[test]
    fn only_openly_licensed_shots_are_kept_one_every_few_meters() {
        let body: Value =
            serde_json::from_str(include_str!("../tests/fixtures/panoramax/search.json")).unwrap();
        let features = body["features"].as_array().unwrap();
        let flat = |latitude: f64, longitude: f64| [longitude * 78_000.0, latitude * 111_320.0];

        let shots: Vec<Shot> = features.iter().filter_map(|feature| shot_from(feature, &flat)).collect();
        let area = Area {
            min_x: f64::NEG_INFINITY,
            min_y: f64::NEG_INFINITY,
            max_x: f64::INFINITY,
            max_y: f64::INFINITY,
        };
        let count = shots.len();
        let kept = spread(shots, &area);

        assert_eq!(count, 10);
        assert!(kept.len() <= count && !kept.is_empty());
        assert!(kept.iter().all(|shot| shot.lens == Lens::Panorama && shot.url.ends_with(".jpg")));
        for (index, shot) in kept.iter().enumerate() {
            assert!(kept[index + 1..].iter().all(|other| {
                (other.position[0] - shot.position[0]).hypot(other.position[1] - shot.position[1]) >= SPACING
            }));
        }
    }
}
