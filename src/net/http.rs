use crate::net::cache;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use ureq::Body;
use ureq::http::Response;

const ATTEMPTS: u64 = 5;
const LIMITED_PAUSE: Duration = Duration::from_secs(20);
const PIECES: u64 = 8;
const PIECES_ABOVE: u64 = 8 << 20;

static LIMITED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

pub fn call(
    request: impl Fn() -> Result<Response<Body>, ureq::Error>,
) -> Result<Response<Body>, ureq::Error> {
    call_retrying(true, request)
}

fn call_retrying(
    retry_limited: bool,
    request: impl Fn() -> Result<Response<Body>, ureq::Error>,
) -> Result<Response<Body>, ureq::Error> {
    let mut attempt = 1;
    loop {
        match request() {
            Err(ureq::Error::StatusCode(429)) if !retry_limited => {
                return Err(ureq::Error::StatusCode(429));
            }
            Err(
                ureq::Error::StatusCode(429 | 500..=599)
                | ureq::Error::Io(_)
                | ureq::Error::Timeout(_),
            ) if attempt < ATTEMPTS => {
                thread::sleep(Duration::from_secs(1 << attempt));
                attempt += 1;
            }
            result => return result,
        }
    }
}

pub fn get(url: &str, query: &[(&str, &str)]) -> crate::Result<Vec<u8>> {
    download(url, query, true)
}

pub fn get_unless_limited(url: &str, query: &[(&str, &str)]) -> crate::Result<Vec<u8>> {
    download(url, query, false)
}

fn download(url: &str, query: &[(&str, &str)], patient: bool) -> crate::Result<Vec<u8>> {
    let key = query
        .iter()
        .fold(url.to_string(), |key, (name, value)| format!("{key}&{name}={value}"));
    cache::remembered(&key, || {
        if !patient && limited_until().is_some_and(|until| Instant::now() < until) {
            return Err(format!("{url} limits its calls, skipped for {} s", LIMITED_PAUSE.as_secs()).into());
        }
        let mut response = call_retrying(patient, || {
            query
                .iter()
                .fold(ureq::get(url), |request, (name, value)| request.query(*name, *value))
                .call()
        })
        .inspect_err(|error| {
            if !patient && matches!(error, ureq::Error::StatusCode(429)) {
                *LIMITED_UNTIL.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) =
                    Some(Instant::now() + LIMITED_PAUSE);
            }
        })?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(u64::MAX)
            .read_to_vec()?;
        if refused(&bytes) {
            let text = String::from_utf8_lossy(&bytes[..bytes.len().min(400)]).into_owned();
            return Err(format!("the service refused the request: {text}").into());
        }
        Ok(bytes)
    })
}

pub fn get_in_pieces(url: &str) -> crate::Result<Vec<u8>> {
    cache::remembered(url, || {
        let length = call(|| ureq::head(url).call())?
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|&length| length >= PIECES_ABOVE);
        let Some(length) = length else {
            return Ok(call(|| ureq::get(url).call())?.body_mut().with_config().limit(u64::MAX).read_to_vec()?);
        };
        let pieces = thread::scope(|scope| {
            let workers: Vec<_> = byte_ranges(length)
                .into_iter()
                .map(|(start, end)| scope.spawn(move || byte_range(url, start, end)))
                .collect();
            workers
                .into_iter()
                .map(|worker| worker.join().unwrap_or_else(|_| Err("a download piece stopped short".into())))
                .collect::<crate::Result<Vec<_>>>()
        })?;
        Ok(pieces.concat())
    })
}

fn byte_ranges(length: u64) -> Vec<(u64, u64)> {
    let piece = length.div_ceil(PIECES).max(1);
    (0..length.div_ceil(piece)).map(|index| (index * piece, ((index + 1) * piece).min(length) - 1)).collect()
}

fn byte_range(url: &str, start: u64, end: u64) -> crate::Result<Vec<u8>> {
    let mut attempt = 1;
    loop {
        match whole_range(url, start, end) {
            Err(_) if attempt < ATTEMPTS => {
                thread::sleep(Duration::from_secs(1 << attempt));
                attempt += 1;
            }
            result => return result,
        }
    }
}

fn whole_range(url: &str, start: u64, end: u64) -> crate::Result<Vec<u8>> {
    let range = format!("bytes={start}-{end}");
    let mut response = call(|| ureq::get(url).header("Range", &range).call())?;
    let answered_from = response
        .headers()
        .get("content-range")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("bytes "))
        .and_then(|value| value.split('-').next())
        .and_then(|value| value.parse::<u64>().ok());
    let bytes = response.body_mut().with_config().limit(u64::MAX).read_to_vec()?;
    if answered_from != Some(start) || bytes.len() as u64 != end - start + 1 {
        return Err(format!("{url} did not answer the byte range {range} whole").into());
    }
    Ok(bytes)
}

fn limited_until() -> Option<Instant> {
    *LIMITED_UNTIL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn refused(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1_000)];
    let tail = &bytes[bytes.len().saturating_sub(2_000)..];
    let holds = |part: &[u8], text: &[u8]| part.windows(text.len()).any(|window| window == text);
    let exception_report = bytes.starts_with(b"<") && holds(head, b"ExceptionReport");
    exception_report || (holds(tail, b"\"remark\"") && holds(tail, b"runtime error"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_file_is_asked_in_byte_ranges_that_cover_it_exactly_once() {
        let ranges = byte_ranges(148_199_939);

        assert_eq!(ranges.len() as u64, PIECES);
        assert_eq!(ranges[0].0, 0);
        assert_eq!(ranges.last().unwrap().1, 148_199_938);
        assert!(ranges.windows(2).all(|pair| pair[1].0 == pair[0].1 + 1));
    }

    #[test]
    fn an_error_report_or_an_overpass_answer_cut_short_is_refused_but_a_feature_list_in_xml_is_kept() {
        let cut_short = b"{\n  \"version\": 0.6,\n  \"elements\": [\n\n  ],\n  \"remark\": \"runtime error: Query timed out in \\\"query\\\" at line 1 after 181 seconds.\"\n}\n";
        let fine = br#"{"version":0.6,"elements":[{"type":"way","id":1}]}"#;

        assert!(refused(cut_short));
        assert!(!refused(fine));
        assert!(refused(b"<?xml version=\"1.0\"?><ows:ExceptionReport/>"));
        assert!(refused(b"<?xml version='1.0' encoding=\"UTF-8\"?>\n<ServiceExceptionReport version=\"1.3.0\">"));
        assert!(!refused(b"<?xml version='1.0' encoding=\"UTF-8\" ?>\n<wfs:FeatureCollection xmlns:gml=\"http://www.opengis.net/gml\">"));
    }
}
