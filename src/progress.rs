use console::style;
use indicatif::{MultiProgress, ProgressBar, ProgressStyle};
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const TICKS: &str = "-\\|/ ";

fn bars() -> &'static MultiProgress {
    static BARS: OnceLock<MultiProgress> = OnceLock::new();
    BARS.get_or_init(MultiProgress::new)
}

fn tiles() -> &'static Mutex<Option<ProgressBar>> {
    static TILES: Mutex<Option<ProgressBar>> = Mutex::new(None);
    &TILES
}

fn say(line: String) {
    if bars().is_hidden() {
        eprintln!("{line}");
    } else {
        bars().suspend(|| eprintln!("{line}"));
    }
}

pub fn title(text: &str) {
    say(format!("\n{}", style(text).bold()));
}

pub fn note(text: &str) {
    say(format!("  {}", style(text).dim()));
}

pub fn warn(text: &str) {
    static SAID: Mutex<Option<HashSet<String>>> = Mutex::new(None);
    let first_time = SAID
        .lock()
        .is_ok_and(|mut said| said.get_or_insert_with(HashSet::new).insert(text.to_string()));
    if first_time {
        say(format!("  {} {text}", style("!").yellow().bold()));
    }
}

pub fn step<T>(label: &str, work: impl FnOnce() -> crate::Result<T>) -> crate::Result<T> {
    let spinner = bars().add(ProgressBar::new_spinner());
    spinner.set_style(
        ProgressStyle::with_template("  {spinner:.cyan} {msg} {elapsed:.dim}")
            .expect("a valid template")
            .tick_chars(TICKS),
    );
    spinner.set_message(label.to_string());
    spinner.enable_steady_tick(Duration::from_millis(120));
    let started = Instant::now();
    let done = work();
    spinner.finish_and_clear();
    bars().remove(&spinner);
    let within_tile = tiles().lock().is_ok_and(|tiles| tiles.is_some());
    let took = style(duration(started.elapsed())).dim();
    match &done {
        Ok(_) if within_tile => {}
        Ok(_) => say(format!("  {} {label} {took}", style("ok").green().bold())),
        Err(error) => say(format!("  {} {label}: {error}", style("failed").red().bold())),
    }
    done
}

pub fn start_tiles(count: u64) {
    let bar = bars().add(ProgressBar::new(count));
    bar.set_style(
        ProgressStyle::with_template(
            "  {spinner:.cyan} tiles [{bar:32.cyan/blue}] {pos}/{len}  {elapsed} so far, about {eta} left",
        )
        .expect("a valid template")
        .tick_chars(TICKS)
        .progress_chars("=> "),
    );
    bar.enable_steady_tick(Duration::from_millis(120));
    if let Ok(mut tiles) = tiles().lock() {
        *tiles = Some(bar);
    }
}

pub fn tile_done() {
    if let Ok(tiles) = tiles().lock()
        && let Some(bar) = tiles.as_ref()
    {
        bar.inc(1);
    }
}

pub fn finish_tiles() {
    let Some(bar) = tiles().lock().ok().and_then(|mut tiles| tiles.take()) else {
        return;
    };
    let (count, took) = (bar.position(), bar.elapsed());
    bar.finish_and_clear();
    bars().remove(&bar);
    say(format!(
        "  {} {count} tiles {}",
        style("ok").green().bold(),
        style(duration(took)).dim()
    ));
}

pub fn recap(rows: &[(&str, String)], files: &[(String, u64, String)]) {
    let width = rows.iter().map(|(label, _)| label.len()).max().unwrap_or(0);
    println!();
    for (label, value) in rows {
        println!("  {}  {value}", style(format!("{label:<width$}")).bold());
    }
    if files.is_empty() {
        return;
    }
    println!("\n  {}", style("Files").bold());
    let name_width = files.iter().map(|(name, _, _)| name.len()).max().unwrap_or(0);
    for (name, bytes, what) in files {
        println!(
            "    {name:<name_width$}  {:>9}  {}",
            megabytes(*bytes),
            style(what).dim()
        );
    }
    println!();
}

pub fn duration(took: Duration) -> String {
    let seconds = took.as_secs_f64();
    if seconds < 60.0 {
        format!("{seconds:.1} s")
    } else {
        let whole = seconds.round() as u64;
        format!("{} min {:02} s", whole / 60, whole % 60)
    }
}

pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1e6)
}

pub fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    grouped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_durations_and_sizes_read_the_way_people_write_them() {
        assert_eq!(grouped(1_402_331), "1,402,331");
        assert_eq!(grouped(999), "999");
        assert_eq!(duration(Duration::from_millis(12_340)), "12.3 s");
        assert_eq!(duration(Duration::from_secs(102)), "1 min 42 s");
        assert_eq!(megabytes(38_200_000), "38.2 MB");
    }
}
