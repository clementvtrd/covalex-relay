use crate::{
    lines::{Line, Lines},
    parser::Objective,
    places::{read_corrections, Location, Places},
};
use std::collections::{HashMap, HashSet};
use std::io::{self, BufRead};

#[derive(Default)]
pub struct Replay {
    pub missions: Vec<Vec<Objective>>,
    pub oversized_lines: usize,
    pub(crate) places: Places,
    pub(crate) ended: HashSet<String>,
    pub(crate) titles: HashMap<String, String>,
}

impl Replay {
    pub fn location(&self, objective: &Objective) -> Location {
        self.places.resolve(objective)
    }

    pub fn quantity(&self, objective: &Objective) -> Option<u32> {
        self.places.quantity(objective)
    }

    pub fn resource(&self, objective: &Objective) -> Option<&str> {
        self.places.resource(objective)
    }
}

pub fn read_log(reader: impl BufRead) -> io::Result<Replay> {
    let mut replay = read_lines(reader, true)?;
    replay.places.set_corrections(read_corrections()?);
    Ok(replay)
}

pub(crate) fn read_lines(mut reader: impl BufRead, include_unterminated: bool) -> io::Result<Replay> {
    let mut replay = Replay::default();
    let mut mission_indices = HashMap::new();
    let mut seen = HashSet::new();
    let mut lines = Lines::default();
    loop {
        let chunk = reader.fill_buf()?;
        let eof = chunk.is_empty();
        let newline = chunk.iter().position(|byte| *byte == b'\n');
        let length = newline.map_or(chunk.len(), |index| index + 1);
        lines.push(&chunk[..length]);
        reader.consume(length);

        if newline.is_some() || (eof && include_unterminated) {
            match lines.finish() {
                Line::Marker(mut objective) => {
                    let key = (objective.mission_id.clone(), objective.objective_id.clone());
                    if seen.insert(key) {
                        replay.places.add_marker(&mut objective);
                        let index = *mission_indices.entry(objective.mission_id.clone())
                            .or_insert_with(|| {
                                replay.missions.push(Vec::new());
                                replay.missions.len() - 1
                            });
                        replay.missions[index].push(objective);
                    }
                }
                Line::Label(label) => {
                    replay.places.add_label(label);
                }
                Line::JoinedUniverse => replay.places.begin_session(),
                Line::Oversized => replay.oversized_lines += 1,
                Line::Accepted { mission, title } => {
                    replay.titles.insert(mission, title);
                }
                Line::Ended(mission) => {
                    replay.ended.insert(mission);
                }
                Line::Other => {}
            }
        }
        if eof {
            return Ok(replay);
        }
    }
}
