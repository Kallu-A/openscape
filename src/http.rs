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
            Err(ureq::Error::StatusCode(429 | 500..=599)) if attempt < ATTEMPTS => {
                thread::sleep(Duration::from_secs(attempt));
                attempt += 1;
            }
            result => return result,
        }
    }
}
