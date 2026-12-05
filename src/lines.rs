use crate::parser::{parse_objective, Objective};
use crate::places::{objective_notification, parse_label, PlaceLabel};

const MAX_LINE_BYTES: usize = 64 * 1024;

pub(crate) enum Line {
    Marker(Objective),
    Label(PlaceLabel),
    Accepted { mission: String, title: String },
    JoinedUniverse,
    Oversized,
    Other,
}

#[derive(Default)]
pub(crate) struct Lines {
    pending: Vec<u8>,
    oversized: bool,
}

impl Lines {
    pub(crate) fn push(&mut self, bytes: &[u8]) {
        if self.pending.len() + bytes.len() > MAX_LINE_BYTES {
            self.oversized = true;
        } else if !self.oversized {
            self.pending.extend_from_slice(bytes);
        }
    }

    pub(crate) fn finish(&mut self) -> Line {
        let line = if std::mem::take(&mut self.oversized) {
            Line::Oversized
        } else {
            match std::str::from_utf8(&self.pending) {
                Ok(text) if text.contains("[Notice] <Join PU> address[") => Line::JoinedUniverse,
                Ok(text) => parse_objective(text).map(Line::Marker)
                    .or_else(|| accepted(text))
                    .or_else(|| parse_label(text).map(Line::Label))
                    .unwrap_or(Line::Other),
                Err(_) => Line::Other,
            }
        };
        self.pending.clear();
        line
    }
}

fn accepted(line: &str) -> Option<Line> {
    let (text, mission, objective) = objective_notification(line)?;
    if mission.is_empty() || !objective.is_empty() {
        return None;
    }
    let title = text.strip_prefix("Contrat accepté :")
        .or_else(|| text.strip_prefix("Contract Accepted:"))?
        .trim().trim_end_matches(':').trim();
    if title.is_empty() {
        return None;
    }
    Some(Line::Accepted { mission: mission.into(), title: title.into() })
}
