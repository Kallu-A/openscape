use super::{LAMP_HEAD_VERTICES, LAMP_REACH, Mesh};
use std::collections::HashMap;

impl Mesh {
    pub fn turn_to_night(&mut self) {
        self.night = true;
        let mut nearby: HashMap<(i32, i32), Vec<[f32; 3]>> = HashMap::new();
        for &lamp in &self.lamps {
            let bucket = (
                (lamp[0] / LAMP_REACH).floor() as i32,
                (lamp[1] / LAMP_REACH).floor() as i32,
            );
            nearby.entry(bucket).or_default().push(lamp);
        }
        for (color, position) in self.ground_colors.iter_mut().zip(&self.ground_positions) {
            let [red, green, blue] = *color;
            let dusk = [red * 0.62, green * 0.64, blue * 0.74];
            let (column, row) = (
                (position[0] / LAMP_REACH).floor() as i32,
                (position[1] / LAMP_REACH).floor() as i32,
            );
            let glow = (-1..=1)
                .flat_map(|i| (-1..=1).map(move |j| (column + i, row + j)))
                .filter_map(|bucket| nearby.get(&bucket))
                .flatten()
                .map(|lamp| {
                    let distance = (lamp[0] - position[0]).hypot(lamp[1] - position[1]);
                    (1.0 - distance / LAMP_REACH).max(0.0).powi(2)
                })
                .fold(0.0_f32, f32::max);
            let warm = [1.0, 0.85, 0.6];
            *color = [0, 1, 2].map(|k| dusk[k] + glow * (warm[k] - dusk[k]).max(0.0));
        }
        for color in self
            .painted_colors
            .iter_mut()
            .chain(self.roofs.iter_mut().flat_map(|roof| roof.colors.iter_mut()))
        {
            *color = color.map(|channel| channel * 0.55);
        }
        for color in self.street_walls.iter_mut().flat_map(|wall| wall.colors.iter_mut()) {
            *color = color.map(|channel| channel * 0.42);
        }
        for &first in &self.lamp_heads {
            for color in
                &mut self.painted_colors[first as usize..(first + LAMP_HEAD_VERTICES) as usize]
            {
                *color = [1.0, 0.88, 0.62];
            }
        }
        if let Some(horizon) = &mut self.horizon {
            for color in &mut horizon.colors {
                *color = color.map(|channel| channel * 0.45);
            }
        }
    }

    pub fn turn_to_winter(&mut self) {
        self.winter = true;
        let snow = [0.93, 0.95, 0.98];
        for color in self.roofs.iter_mut().flat_map(|roof| roof.colors.iter_mut()) {
            *color = [0, 1, 2].map(|k| color[k] + 0.75 * (snow[k] - color[k]));
        }
        for crown in &self.crowns {
            let range = crown.first as usize..crown.end as usize;
            let heights = self.painted_positions[range.clone()]
                .iter()
                .map(|position| position[2]);
            let low = heights.clone().fold(f32::INFINITY, f32::min);
            let high = heights.fold(f32::NEG_INFINITY, f32::max);
            for index in range {
                let share = (self.painted_positions[index][2] - low) / (high - low).max(0.01);
                let bare = if crown.conifer {
                    self.painted_colors[index].map(|channel| channel * 0.85)
                } else {
                    [0.42, 0.38, 0.35].map(|channel| channel * (0.6 + 0.4 * share))
                };
                let snowed =
                    ((share - 0.5) / 0.5).clamp(0.0, 1.0) * if crown.conifer { 0.7 } else { 0.85 };
                self.painted_colors[index] =
                    [0, 1, 2].map(|k| bare[k] + snowed * (snow[k] - bare[k]));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh::Crown;

    #[test]
    fn at_night_the_street_under_a_lamp_post_is_lit_and_further_away_it_stays_dark() {
        let mut mesh = Mesh {
            ground_positions: vec![[1.0, 0.0, 0.0], [30.0, 0.0, 0.0]],
            ground_colors: vec![[1.0; 3]; 2],
            lamps: vec![[0.0, 0.0, 0.0]],
            ..Mesh::default()
        };

        mesh.turn_to_night();

        assert!(mesh.ground_colors[0][0] > 0.85);
        assert!(mesh.ground_colors[1][0] < 0.65);
    }

    #[test]
    fn in_winter_tree_tops_turn_white_and_their_lower_crown_stays_darker() {
        let mut mesh = Mesh {
            painted_positions: vec![[0.0, 0.0, 4.0], [0.0, 0.0, 8.0], [0.0, 0.0, 12.0]],
            painted_colors: vec![[0.3, 0.5, 0.25]; 3],
            crowns: vec![Crown {
                first: 0,
                end: 3,
                conifer: false,
            }],
            ..Mesh::default()
        };

        mesh.turn_to_winter();

        assert!(mesh.painted_colors[2].iter().all(|&channel| channel > 0.8));
        assert!(mesh.painted_colors[0][0] < 0.4);
    }
}
