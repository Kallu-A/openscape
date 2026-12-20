use console::style;
use indicatif::{MultiProgress, ProgressBar, ProgressState, ProgressStyle};
use std::fmt::Write;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const TICKS: &str = "-\\|/ ";

fn bars() -> &'static MultiProgress {
    static BARS: OnceLock<MultiProgress> = OnceLock::new();
    BARS.get_or_init(MultiProgress::new)
}

struct Tiles {
    done: u64,
    count: u64,
    started: Instant,
}

fn tiles() -> &'static Mutex<Option<Tiles>> {
    static TILES: Mutex<Option<Tiles>> = Mutex::new(None);
    &TILES
}

fn overall() -> &'static Mutex<Option<ProgressBar>> {
    static OVERALL: Mutex<Option<ProgressBar>> = Mutex::new(None);
    &OVERALL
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

pub fn fail(error: &str) {
    finish_plan();
    say(format!("\n{} {error}", style("error:").red().bold()));
    let lowered = error.to_lowercase();
    let unreachable = [
        "lookup address",
        "name resolution",
        "connection refused",
        "connection reset",
        "timed out",
        "network is unreachable",
    ]
    .iter()
    .any(|sign| lowered.contains(sign));
    if unreachable {
        say(format!(
            "  {} the open data services could not be reached: check the internet connection, \
             or a VPN or proxy in the way, then run again; what was already downloaded is kept",
            style("hint:").yellow().bold()
        ));
    }
}

pub fn plan(total: u64, settled: u64) {
    let bar = bars().add(ProgressBar::new(total.max(1)));
    bar.set_style(
        ProgressStyle::with_template(
            "  {spinner:.cyan} [{bar:30.cyan/blue}] {percent:>3}%  {msg}  {elapsed} so far{left}",
        )
        .expect("a valid template")
        .with_key("left", move |state: &ProgressState, out: &mut dyn Write| {
            let _ = out.write_str(&time_left(state.pos(), state.len().unwrap_or(0), settled, state.elapsed()));
        })
        .tick_chars(TICKS)
        .progress_chars("=> "),
    );
    bar.enable_steady_tick(Duration::from_millis(120));
    if let Ok(mut overall) = overall().lock()
        && let Some(previous) = overall.replace(bar)
    {
        previous.finish_and_clear();
        bars().remove(&previous);
    }
}

fn time_left(done: u64, total: u64, settled: u64, elapsed: Duration) -> String {
    if done < settled.max(1) || done >= total {
        return ", working out the time left".to_string();
    }
    let left = elapsed.mul_f64((total - done) as f64 / done as f64);
    format!(", about {} left", duration(left))
}

pub fn finish_plan() {
    if let Some(bar) = overall().lock().ok().and_then(|mut overall| overall.take()) {
        bar.finish_and_clear();
        bars().remove(&bar);
    }
}

pub fn step<T>(
    label: &str,
    share: u64,
    work: impl FnOnce() -> crate::Result<T>,
) -> crate::Result<T> {
    let within = tiles()
        .lock()
        .ok()
        .and_then(|tiles| tiles.as_ref().map(|tiles| format!("tile {} of {}: ", tiles.done + 1, tiles.count)));
    if let Ok(overall) = overall().lock()
        && let Some(bar) = overall.as_ref()
    {
        bar.set_message(format!("{}{label}", within.clone().unwrap_or_default()));
    }
    let started = Instant::now();
    let done = work();
    if let Ok(overall) = overall().lock()
        && let Some(bar) = overall.as_ref()
    {
        bar.inc(share);
    }
    let took = style(duration(started.elapsed())).dim();
    match &done {
        Ok(_) if within.is_some() => {}
        Ok(_) => say(format!("  {} {label} {took}", style("ok").green().bold())),
        Err(_) => say(format!(
            "  {} {}{label}",
            style("failed").red().bold(),
            within.unwrap_or_default()
        )),
    }
    done
}

pub fn start_tiles(count: u64) {
    if let Ok(mut tiles) = tiles().lock() {
        *tiles = Some(Tiles {
            done: 0,
            count,
            started: Instant::now(),
        });
    }
}

pub fn tile_done() {
    if let Ok(mut tiles) = tiles().lock()
        && let Some(tiles) = tiles.as_mut()
    {
        tiles.done += 1;
    }
}

pub fn finish_tiles() {
    let Some(tiles) = tiles().lock().ok().and_then(|mut tiles| tiles.take()) else {
        return;
    };
    say(format!(
        "  {} {} tiles {}",
        style("ok").green().bold(),
        tiles.done,
        style(duration(tiles.started.elapsed())).dim()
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

    #[test]
    fn the_time_left_waits_for_a_first_heavy_step_then_follows_the_average_pace() {
        let elapsed = Duration::from_secs(40);

        assert_eq!(
            time_left(4, 100, 34, elapsed),
            ", working out the time left"
        );
        assert_eq!(time_left(40, 100, 34, elapsed), ", about 1 min 00 s left");
    }
}
