use crate::cache;
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};
use ureq::Body;
use ureq::http::Response;

const ATTEMPTS: u64 = 5;
const LIMITED_PAUSE: Duration = Duration::from_secs(20);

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
                thread::sleep(Duration::from_secs(attempt));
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
        let refusal = [b"<?xml".as_slice(), b"<ServiceExceptionReport", b"<ows:ExceptionReport"];
        if refusal.iter().any(|start| bytes.starts_with(start)) {
            let text = String::from_utf8_lossy(&bytes[..bytes.len().min(400)]).into_owned();
            return Err(format!("the service refused the request: {text}").into());
        }
        Ok(bytes)
    })
}

fn limited_until() -> Option<Instant> {
    *LIMITED_UNTIL.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}
