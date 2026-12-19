use crate::scene::ColoredPoint;
use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

pub fn write(path: &Path, points: &[ColoredPoint], credit: &str) -> io::Result<()> {
    let mut file = BufWriter::new(File::create(path)?);
    write_to(&mut file, points, credit)?;
    file.flush()
}

fn write_to(out: &mut impl Write, points: &[ColoredPoint], credit: &str) -> io::Result<()> {
    write!(
        out,
        "ply\n\
         format binary_little_endian 1.0\n\
         comment Data: {credit}\n\
         element vertex {}\n\
         property float x\n\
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
        points.len()
    )?;
    for point in points {
        for value in point.position.iter().chain(&point.normal) {
            out.write_all(&value.to_le_bytes())?;
        }
        out.write_all(&point.color)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_announces_every_point_then_holds_its_position_normal_and_color() {
        let points = [
            ColoredPoint {
                position: [0.0, 1.0, 2.0],
                normal: [0.0, 0.0, 1.0],
                color: [10, 20, 30],
            },
            ColoredPoint {
                position: [3.0, 4.0, 5.0],
                normal: [1.0, 0.0, 0.0],
                color: [40, 50, 60],
            },
        ];
        let mut bytes = Vec::new();

        write_to(&mut bytes, &points, "IGN").unwrap();

        let header_end = bytes
            .windows(11)
            .position(|window| window == b"end_header\n")
            .unwrap()
            + 11;
        let header = String::from_utf8_lossy(&bytes[..header_end]);
        assert!(header.contains("element vertex 2\n"));
        assert_eq!(bytes.len() - header_end, 2 * 27);
    }

    #[test]
    fn the_file_states_it_has_no_face_so_viewers_do_not_join_the_points() {
        let mut bytes = Vec::new();

        write_to(&mut bytes, &[], "IGN").unwrap();

        assert!(String::from_utf8_lossy(&bytes).contains("element face 0\n"));
    }
}
