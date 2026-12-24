use super::Tally;
use super::progress::{self, grouped};
use crate::Args;
use crate::country::{Country, Place};
use crate::net::cache;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub fn report(
    country: &dyn Country,
    args: &Args,
    place: &Place,
    tally: &Tally,
    took: Duration,
    files: Vec<(PathBuf, String)>,
) {
    let share = |count: usize| count * 100 / tally.points.max(1);
    let stand_in = if tally.stand_in {
        ", partly stand-in points where the LiDAR survey does not reach yet"
    } else {
        ""
    };
    let (downloaded, reused) = cache::traffic();
    let downloads = if reused > 0 {
        format!(
            "{} downloaded, {} reused from the cache",
            progress::megabytes(downloaded),
            progress::megabytes(reused)
        )
    } else {
        format!("{} downloaded", progress::megabytes(downloaded))
    };
    let options: Vec<&str> = [
        (args.night, "night"),
        (args.winter, "winter"),
        (args.roof_textures, "roof textures"),
        (args.history, "photos of the past"),
        (args.game, "game export"),
        (args.no_windows, "bare walls"),
        (args.no_horizon, "no landscape"),
    ]
    .iter()
    .filter(|(chosen, _)| *chosen)
    .map(|(_, option)| *option)
    .collect();
    let mut rows = vec![
        (
            "Place",
            format!(
                "{} ({:.4}, {:.4})",
                place.label, place.latitude, place.longitude
            ),
        ),
        (
            "Square",
            format!(
                "{0:.0} x {0:.0} m around {1} {2:.0}, {3:.0}",
                2.0 * args.radius,
                country.coordinates(),
                place.x,
                place.y
            ),
        ),
        (
            "Points",
            format!(
                "{}: ground {}%, buildings {}%, vegetation {}%{stand_in}",
                grouped(tally.points),
                share(tally.ground),
                share(tally.built),
                share(tally.vegetation)
            ),
        ),
        ("Buildings", grouped(tally.buildings)),
        (
            "Around",
            [
                counted(tally.streets, "named street"),
                counted(tally.railways, "railway"),
                counted(tally.waters, "water surface"),
                counted(tally.trees, "tree"),
                counted(tally.lamps, "lamp post"),
            ]
            .join(", "),
        ),
        ("Downloads", downloads),
        ("Time", progress::duration(took)),
    ];
    if tally.sales > 0 {
        rows.push((
            "Prices",
            format!(
                "{} on {}",
                counted(tally.sales, "home sale"),
                counted(tally.priced, "building")
            ),
        ));
    }
    if tally.dated + tally.labeled > 0 {
        rows.push((
            "Records",
            format!(
                "{} with a construction year, {} with an energy label",
                counted(tally.dated, "building"),
                tally.labeled
            ),
        ));
    }
    if !options.is_empty() {
        rows.push(("Options", options.join(", ")));
    }
    let files: Vec<(String, u64, String)> = files
        .into_iter()
        .map(|(path, what)| (path.display().to_string(), size_of(&path), what))
        .collect();
    progress::title("Done");
    progress::recap(&rows, &files);
}

fn counted(count: usize, thing: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{} {thing}{plural}", grouped(count))
}

fn size_of(path: &Path) -> u64 {
    match fs::read_dir(path) {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok()?.metadata().ok())
            .map(|metadata| metadata.len())
            .sum(),
        Err(_) => fs::metadata(path).map_or(0, |metadata| metadata.len()),
    }
}
