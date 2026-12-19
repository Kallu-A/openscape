use crate::scene::ColoredPoint;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

pub fn write(path: &Path, points: &[ColoredPoint]) -> io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    write_to(&mut file, points)?;
    file.flush()
}

fn write_to(out: &mut impl Write, points: &[ColoredPoint]) -> io::Result<()> {
    write!(
        out,
        "ply\n\
         format binary_little_endian 1.0\n\
         comment Data: IGN LiDAR HD and BD ORTHO, Licence Ouverte 2.0\n\
         element vertex {}\n\
         property float x\n\
         property float y\n\
         property float z\n\
         property uchar red\n\
         property uchar green\n\
         property uchar blue\n\
         end_header\n",
        points.len()
    )?;
    for point in points {
        for coordinate in point.position {
            out.write_all(&coordinate.to_le_bytes())?;
        }
        out.write_all(&point.color)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_announces_every_point_then_holds_fifteen_bytes_for_each() {
        let points = [
            ColoredPoint { position: [0.0, 1.0, 2.0], color: [10, 20, 30] },
            ColoredPoint { position: [3.0, 4.0, 5.0], color: [40, 50, 60] },
        ];
        let mut bytes = Vec::new();

        write_to(&mut bytes, &points).unwrap();

        let header_end = bytes.windows(11).position(|window| window == b"end_header\n").unwrap() + 11;
        let header = String::from_utf8_lossy(&bytes[..header_end]);
        assert!(header.contains("element vertex 2\n"));
        assert_eq!(bytes.len() - header_end, 2 * 15);
    }
}
