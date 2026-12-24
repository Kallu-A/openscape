use crate::net::cache;
use crate::net::http::call;
use std::io::{self, Read, Seek, SeekFrom};

pub struct RangeReader {
    url: String,
    length: u64,
    position: u64,
    chunk_start: u64,
    chunk: Vec<u8>,
}

impl RangeReader {
    pub fn open(url: &str) -> crate::Result<Self> {
        let response = call(|| ureq::head(url).call())?;
        let length = response
            .headers()
            .get("content-length")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok())
            .ok_or("the LiDAR tile server did not give the file size")?;
        Ok(Self {
            url: url.to_string(),
            length,
            position: 0,
            chunk_start: 0,
            chunk: Vec::new(),
        })
    }

    fn fetch(&mut self, wanted: usize) -> io::Result<()> {
        let end = (self.position + wanted.max(1 << 20) as u64).min(self.length);
        let range = format!("bytes={}-{}", self.position, end - 1);
        let (url, position) = (&self.url, self.position);
        let key = format!("{url}#{}#{range}", self.length);
        self.chunk = cache::remembered(&key, || {
            let mut response = call(|| ureq::get(url).header("Range", &range).call())?;
            let answered_from = response
                .headers()
                .get("content-range")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.strip_prefix("bytes "))
                .and_then(|value| value.split('-').next())
                .and_then(|value| value.parse::<u64>().ok());
            if answered_from != Some(position) {
                return Err(format!(
                    "the LiDAR tile server did not answer the byte range {range} (status {})",
                    response.status()
                )
                .into());
            }
            Ok(response
                .body_mut()
                .with_config()
                .limit(u64::MAX)
                .read_to_vec()?)
        })
        .map_err(io::Error::other)?;
        self.chunk_start = self.position;
        Ok(())
    }
}

impl Read for RangeReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.position >= self.length || buf.is_empty() {
            return Ok(0);
        }
        let chunk_end = self.chunk_start + self.chunk.len() as u64;
        if self.position < self.chunk_start || self.position >= chunk_end {
            self.fetch(buf.len())?;
        }
        let offset = (self.position - self.chunk_start) as usize;
        let count = buf.len().min(self.chunk.len() - offset);
        buf[..count].copy_from_slice(&self.chunk[offset..offset + count]);
        self.position += count as u64;
        Ok(count)
    }
}

impl Seek for RangeReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.position = match pos {
            SeekFrom::Start(position) => Some(position),
            SeekFrom::End(delta) => self.length.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.position.checked_add_signed(delta),
        }
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "seek before the start of the file",
            )
        })?;
        Ok(self.position)
    }
}
