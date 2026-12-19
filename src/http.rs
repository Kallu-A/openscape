use crate::cache;
use std::thread;
use std::time::Duration;
use ureq::Body;
use ureq::http::Response;

const ATTEMPTS: u64 = 5;

pub fn call(
    request: impl Fn() -> Result<Response<Body>, ureq::Error>,
) -> Result<Response<Body>, ureq::Error> {
    let mut attempt = 1;
    loop {
        match request() {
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
    let key = query
        .iter()
        .fold(url.to_string(), |key, (name, value)| format!("{key}&{name}={value}"));
    cache::remembered(&key, || {
        let mut response = call(|| {
            query
                .iter()
                .fold(ureq::get(url), |request, (name, value)| request.query(*name, *value))
                .call()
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
