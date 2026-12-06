mod windows;

use crate::{
    lines::{Line, Lines},
    parser::Objective,
    places::{read_corrections, Location, Places},
    replay::read_lines,
};
use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};
use windows::{file_id, DirectoryChanges, FileId};

const ANCHOR_BYTES: usize = 64;
const CATCH_UP_MS: u32 = 1_000;

#[derive(Debug)]
pub enum Event {
    Started,
    Reopened,
    Reset,
    Unavailable(io::Error),
    Objective(Objective, Location),
    LocationUpdated(Objective, Location),
    QuantityUpdated((String, String), Option<u32>),
    ResourceUpdated((String, String), Option<String>),
    ContractAccepted { mission: String, title: String },
    History(Vec<HistoricalContract>),
    ContractEnded(String),
    OversizedLine,
}

#[derive(Debug)]
pub struct HistoricalContract {
    pub mission: String,
    pub title: Option<String>,
    pub objectives: Vec<RecordedObjective>,
}

#[derive(Debug)]
pub struct RecordedObjective {
    pub objective: Objective,
    pub location: Location,
    pub quantity: Option<u32>,
    pub resource: Option<String>,
}

fn recent_contracts(history: &crate::replay::Replay) -> Vec<HistoricalContract> {
    history.missions.iter().rev().filter_map(|objectives| {
        let mission = &objectives.first()?.mission_id;
        if history.ended.contains(mission) {
            return None;
        }
        Some(HistoricalContract {
            mission: mission.clone(),
            title: history.titles.get(mission).cloned(),
            objectives: objectives.iter().map(|objective| RecordedObjective {
                objective: objective.clone(), location: history.location(objective),
                quantity: history.quantity(objective), resource: history.resource(objective).map(str::to_owned),
            }).collect(),
        })
    }).collect()
}

#[derive(Default)]
struct Tail {
    identity: Option<FileId>,
    encountered: bool,
    unavailable: Option<(io::ErrorKind, Option<i32>)>,
    offset: u64,
    anchor: Vec<u8>,
    lines: Lines,
    skip_partial: bool,
    seen: HashSet<(String, String)>,
    places: Places,
    displayed: Vec<RecordedObjective>,
    observed_missions: HashSet<String>,
    announced: HashSet<String>,
    ended: HashSet<String>,
    pending_acceptance: HashMap<String, (Instant, String)>,
}

impl Tail {
    fn poll(&mut self, path: &Path, emit: &mut impl FnMut(Event) -> io::Result<()>) -> io::Result<()> {
        match self.read_available(path, emit)? {
            Ok(()) => self.unavailable = None,
            Err(error) => {
                let signature = (error.kind(), error.raw_os_error());
                if self.unavailable.replace(signature) != Some(signature) {
                    emit(Event::Unavailable(error))?;
                }
            }
        }
        if let Ok(corrections) = read_corrections() {
            if self.places.set_corrections(corrections) {
                self.refresh_locations(emit)?;
            }
        }
        Ok(())
    }

    fn read_available(
        &mut self,
        path: &Path,
        emit: &mut impl FnMut(Event) -> io::Result<()>,
    ) -> io::Result<io::Result<()>> {
        // Keep file I/O failures recoverable while propagating output failures.
        macro_rules! read_or_retry {
            ($operation:expr) => {
                match $operation {
                    Ok(value) => value,
                    Err(error) => return Ok(Err(error)),
                }
            };
        }

        const SHARE_READ_WRITE_DELETE: u32 = 0x07;
        let mut file = read_or_retry!(OpenOptions::new()
            .read(true)
            .share_mode(SHARE_READ_WRITE_DELETE)
            .open(path));
        let identity = read_or_retry!(file_id(&file));
        let length = read_or_retry!(file.metadata()).len();
        let same_file = self.identity.as_ref() == Some(&identity);
        let first = !self.encountered && self.unavailable.is_none();
        if first {
            let size = length.min(ANCHOR_BYTES as u64) as usize;
            let mut anchor = vec![0; size];
            read_or_retry!(file.seek(SeekFrom::Start(length - size as u64)));
            read_or_retry!(file.read_exact(&mut anchor));
            read_or_retry!(file.seek(SeekFrom::Start(0)));
            let mut history = read_or_retry!(read_lines(BufReader::new((&mut file).take(length)), false));
            if let Ok(corrections) = read_corrections() {
                history.places.set_corrections(corrections);
            }
            emit(Event::History(recent_contracts(&history)))?;
            self.ended.extend(history.ended);
            self.places = history.places;
            self.offset = length;
            self.skip_partial = anchor.last().is_some_and(|byte| *byte != b'\n');
            self.anchor = anchor;
            emit(Event::Started)?;
        } else {
            let mut intact = same_file && length >= self.offset;
            if intact && !self.anchor.is_empty() {
                let mut check = [0; ANCHOR_BYTES];
                let size = self.anchor.len();
                read_or_retry!(file.seek(SeekFrom::Start(self.offset - size as u64)));
                read_or_retry!(file.read_exact(&mut check[..size]));
                intact = check[..size] == self.anchor;
            }
            if !intact {
                self.offset = 0;
                self.anchor.clear();
                self.lines = Lines::default();
                self.places.reset();
                self.observed_missions.clear();
                self.pending_acceptance.clear();
                self.displayed.clear();
                self.skip_partial = false;
                emit(if same_file { Event::Reset } else { Event::Reopened })?;
            } else if self.unavailable.is_some() {
                emit(Event::Reopened)?;
            }
        }
        self.identity = Some(identity);
        self.encountered = true;
        read_or_retry!(file.seek(SeekFrom::Start(self.offset)));

        let mut buffer = [0; 8192];
        while self.offset < length {
            let remaining = (length - self.offset).min(buffer.len() as u64) as usize;
            let count = read_or_retry!(file.read(&mut buffer[..remaining]));
            if count == 0 {
                break;
            }
            let bytes = &buffer[..count];
            let tail = bytes.len().saturating_sub(ANCHOR_BYTES);
            let discard = (self.anchor.len() + bytes.len()).saturating_sub(ANCHOR_BYTES);
            self.anchor.drain(..discard.min(self.anchor.len()));
            self.anchor.extend_from_slice(&bytes[tail..]);
            self.offset += count as u64;
            for part in bytes.split_inclusive(|byte| *byte == b'\n') {
                if self.skip_partial {
                    self.skip_partial = !part.ends_with(b"\n");
                    continue;
                }
                self.lines.push(part);
                if part.ends_with(b"\n") {
                    self.finish_line(emit)?;
                }
            }
        }
        Ok(Ok(()))
    }

    fn finish_line(&mut self, emit: &mut impl FnMut(Event) -> io::Result<()>) -> io::Result<()> {
        let evidence_changed = match self.lines.finish() {
            Line::Marker(mut objective) => {
                if self.ended.contains(&objective.mission_id) {
                    return Ok(());
                }
                let changed = self.places.add_marker(&mut objective);
                let key = (objective.mission_id.clone(), objective.objective_id.clone());
                let mission = key.0.clone();
                if self.seen.insert(key.clone()) {
                    let location = self.places.resolve(&objective);
                    let quantity = self.places.quantity(&objective);
                    let resource = self.places.resource(&objective).map(str::to_owned);
                    emit(Event::Objective(objective.clone(), location.clone()))?;
                    if quantity.is_some() {
                        emit(Event::QuantityUpdated(key.clone(), quantity))?;
                    }
                    if resource.is_some() {
                        emit(Event::ResourceUpdated(key, resource.clone()))?;
                    }
                    self.displayed.push(RecordedObjective { objective, location, quantity, resource });
                }
                self.observed_missions.insert(mission.clone());
                if let Some((observed, title)) = self.pending_acceptance.remove(&mission) {
                    if observed.elapsed() < Duration::from_secs(5) {
                        self.announce(mission, title, emit)?;
                    }
                }
                changed
            }
            Line::Accepted { mission, title } => {
                if self.ended.contains(&mission) {
                    return Ok(());
                }
                if self.observed_missions.contains(&mission) {
                    self.announce(mission, title, emit)?;
                } else {
                    self.pending_acceptance.retain(|_, (time, _)| time.elapsed() < Duration::from_secs(5));
                    self.pending_acceptance.insert(mission, (Instant::now(), title));
                }
                false
            }
            Line::Label(label) => self.places.add_label(label),
            Line::Ended(mission) => {
                self.pending_acceptance.remove(&mission);
                self.displayed.retain(|record| record.objective.mission_id != mission);
                if self.ended.insert(mission.clone()) {
                    emit(Event::ContractEnded(mission))?;
                }
                false
            }
            Line::JoinedUniverse => {
                self.places.begin_session();
                self.observed_missions.clear();
                self.pending_acceptance.clear();
                false
            }
            Line::Oversized => return emit(Event::OversizedLine),
            Line::Other => false,
        };
        if evidence_changed {
            self.refresh_locations(emit)?;
        }
        Ok(())
    }

    fn announce(
        &mut self, mission: String, title: String, emit: &mut impl FnMut(Event) -> io::Result<()>,
    ) -> io::Result<()> {
        if self.announced.insert(mission.clone()) {
            emit(Event::ContractAccepted { mission, title })?;
        }
        Ok(())
    }

    fn refresh_locations(&mut self, emit: &mut impl FnMut(Event) -> io::Result<()>) -> io::Result<()> {
        for RecordedObjective { objective, location: previous, quantity: prior_quantity, resource: prior_resource } in &mut self.displayed {
            let location = self.places.resolve(objective);
            if *previous != location {
                emit(Event::LocationUpdated(objective.clone(), location.clone()))?;
                *previous = location;
            }
            let quantity = self.places.quantity(objective);
            if quantity != *prior_quantity {
                emit(Event::QuantityUpdated(
                    (objective.mission_id.clone(), objective.objective_id.clone()), quantity,
                ))?;
                *prior_quantity = quantity;
            }
            let resource = self.places.resource(objective);
            if resource != prior_resource.as_deref() {
                *prior_resource = resource.map(str::to_owned);
                emit(Event::ResourceUpdated(
                    (objective.mission_id.clone(), objective.objective_id.clone()), prior_resource.clone(),
                ))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_excludes_terminal_contracts_and_orders_remaining_most_recent_first() {
        let marker = |mission: &str| format!(
            "<2026-01-01T10:00:00.000Z> [Notice] <CLocalMissionPhaseMarker::CreateMarker> Creating objective marker: missionId [{mission}], generator name [Covalex_Hauling], contract [HaulCargo_Example], contractDefinitionId[example-definition], objectiveId [pickup_1], zoneHostId [42], position [x: 1, y: 2, z: 3]"
        );
        let log = [
            marker("older"), marker("finished"), marker("abandoned"), marker("newer"),
            "<EndMission> MissionId[finished] CompletionType[Complete] Reason[Mission Ended]".into(),
            "<EndMission> MissionId[abandoned] CompletionType[Abandon]".into(),
        ].join("\n");
        let replay = crate::replay::read_lines(log.as_bytes(), true).unwrap();
        let history = recent_contracts(&replay);
        assert_eq!(history.iter().map(|item| item.mission.as_str()).collect::<Vec<_>>(), ["newer", "older"]);
        assert_eq!(history[0].objectives.len(), 1);
    }

    #[test]
    fn acceptance_requires_a_covalex_marker_for_the_same_mission() {
        let mut tail = Tail::default();
        let mut accepted = Vec::new();
        let mut emit = |event| {
            if let Event::ContractAccepted { mission, title } = event {
                accepted.push((mission, title));
            }
            Ok(())
        };
        let notice = |mission: &str| format!(
            "<SHUDEvent_OnNotification> Added notification \"Contrat accepté : Direct [SP]: \" [13] to queue, MissionId: [{mission}], ObjectiveId: []"
        );
        let marker = |mission: &str| format!(
            "<2026-01-01T10:00:00.000Z> [Notice] <CLocalMissionPhaseMarker::CreateMarker> Creating objective marker: missionId [{mission}], generator name [Covalex_Hauling], contract [HaulCargo_Example], contractDefinitionId[example-definition], objectiveId [pickup_1], zoneHostId [42], position [x: 1, y: 2, z: 3]"
        );
        for line in [
            notice("unrelated"), notice("first"), marker("first"), notice("first"),
            marker("second"), notice("second"),
        ] {
            tail.lines.push(line.as_bytes());
            tail.finish_line(&mut emit).unwrap();
        }
        assert_eq!(accepted, [("first".into(), "Direct [SP]".into()), ("second".into(), "Direct [SP]".into())]);
    }
}

pub fn follow(path: &Path, mut emit: impl FnMut(Event) -> io::Result<()>) -> io::Result<()> {
    let path = std::path::absolute(path)?;
    let directory = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "Le chemin doit désigner un fichier")
    })?;
    let mut tail = Tail::default();
    let mut changes = None;
    loop {
        if changes.is_none() {
            changes = DirectoryChanges::open(directory).ok();
        }
        tail.poll(&path, &mut emit)?;
        if let Some(notification) = &changes {
            if notification.wait(CATCH_UP_MS).is_err() {
                changes = None;
                std::thread::sleep(Duration::from_millis(u64::from(CATCH_UP_MS)));
            }
        } else {
            std::thread::sleep(Duration::from_millis(u64::from(CATCH_UP_MS)));
        }
    }
}
