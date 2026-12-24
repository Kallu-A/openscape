use crate::lidar::colors::ColoredPoint;
use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

const COUNT_WIDTH: usize = 20;

pub struct Writer<W: Write + Seek> {
    out: W,
    count_at: u64,
    count: usize,
}

impl Writer<BufWriter<File>> {
    pub fn create(path: &Path, credit: &str) -> io::Result<Self> {
        Self::new(BufWriter::new(File::create(path)?), credit)
    }
}

impl<W: Write + Seek> Writer<W> {
    fn new(mut out: W, credit: &str) -> io::Result<Self> {
        let start = format!(
            "ply\n\
             format binary_little_endian 1.0\n\
             comment Data: {credit}\n\
             element vertex "
        );
        out.write_all(start.as_bytes())?;
        out.write_all(format!("{:<COUNT_WIDTH$}\n", 0).as_bytes())?;
        out.write_all(
            b"property float x\n\
              property float y\n\
              property float z\n\
              property float nx\n\
              property float ny\n\
              property float nz\n\
              property uchar red\n\
              property uchar green\n\
              property uchar blue\n\
              element face 0\n\
              property list uchar int vertex_indices\n\
              end_header\n",
        )?;
        Ok(Self {
            out,
            count_at: start.len() as u64,
            count: 0,
        })
    }

    pub fn add(&mut self, points: &[ColoredPoint]) -> io::Result<()> {
        for point in points {
            for value in point.position.iter().chain(&point.normal) {
                self.out.write_all(&value.to_le_bytes())?;
            }
            self.out.write_all(&point.color)?;
        }
        self.count += points.len();
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.out.seek(SeekFrom::Start(self.count_at))?;
        self.out
            .write_all(format!("{:<COUNT_WIDTH$}", self.count).as_bytes())?;
        self.out.seek(SeekFrom::End(0))?;
        self.out.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn written(batches: &[&[ColoredPoint]]) -> Vec<u8> {
        let mut writer = Writer::new(Cursor::new(Vec::new()), "IGN").unwrap();
        for points in batches {
            writer.add(points).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn header(bytes: &[u8]) -> (String, usize) {
        let end = bytes
            .windows(11)
            .position(|window| window == b"end_header\n")
            .unwrap()
            + 11;
        (String::from_utf8_lossy(&bytes[..end]).into_owned(), end)
    }

    #[test]
    fn points_written_in_batches_are_all_announced_then_stored_with_their_normal_and_color() {
        let first = [ColoredPoint {
            position: [0.0, 1.0, 2.0],
            normal: [0.0, 0.0, 1.0],
            color: [10, 20, 30],
        }];
        let second = [ColoredPoint {
            position: [3.0, 4.0, 5.0],
            normal: [1.0, 0.0, 0.0],
            color: [40, 50, 60],
        }];

        let bytes = written(&[&first, &second]);

        let (header, end) = header(&bytes);
        let announced: Vec<&str> = header
            .lines()
            .find(|line| line.starts_with("element vertex"))
            .unwrap()
            .split_whitespace()
            .collect();
        assert_eq!(announced, ["element", "vertex", "2"]);
        assert_eq!(bytes.len() - end, 2 * 27);
        assert_eq!(&bytes[bytes.len() - 3..], [40, 50, 60]);
    }

    #[test]
    fn the_file_states_it_has_no_face_so_viewers_do_not_join_the_points() {
        let bytes = written(&[]);

        assert!(header(&bytes).0.contains("element face 0\n"));
    }
}
