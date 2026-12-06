use crate::{catalog, parser::Objective};
use std::collections::{BTreeSet, HashMap};
use std::{fs, io::{self, Write}, path::PathBuf};

pub(crate) type ObjectiveKey = (String, String);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Location {
    #[default]
    Unknown,
    Named(String),
    Ambiguous(Vec<String>),
}

pub(crate) struct PlaceLabel {
    key: ObjectiveKey,
    name: String,
    scu: Option<u32>,
    resource: Option<String>,
}

pub(crate) fn objective_notification(line: &str) -> Option<(&str, &str, &str)> {
    let (_, payload) = line.split_once("<SHUDEvent_OnNotification> Added notification \"")?;
    let (message, metadata) = payload.split_once("\" [")?;
    let (_, ids) = metadata.split_once(", MissionId: [")?;
    let (mission, objective) = ids.split_once("], ObjectiveId: [")?;
    let (objective, _) = objective.split_once(']')?;
    Some((message, mission, objective))
}

pub(crate) fn parse_label(line: &str) -> Option<PlaceLabel> {
    let (message, mission, objective) = objective_notification(line)?;
    let (verb, separator) = if objective.starts_with("dropoff_") {
        if message.starts_with("Nouvel objectif : Livrez ") {
            ("Nouvel objectif : Livrez ", " à ")
        } else {
            ("New Objective: Deliver ", " to ")
        }
    } else if objective.starts_with("pickup_") {
        if message.starts_with("Nouvel objectif : Récupérez ") {
            ("Nouvel objectif : Récupérez ", " à ")
        } else {
            ("New Objective: Pick up ", " from ")
        }
    } else {
        return None;
    };
    let message = message.strip_prefix(verb)?;
    let (progress, cargo) = message.split_once(" SCU ")?;
    let scu = progress.split_once('/').and_then(|(done, total)| {
        let done: u32 = done.trim().parse().ok()?;
        let total: u32 = total.trim().parse().ok()?;
        (total > 0 && done <= total).then_some(total)
    });
    let (resource, place) = cargo.rsplit_once(separator)?;
    let resource = resource.trim();
    let resource = ["de ", "d’", "d'", "of "].iter()
        .find_map(|prefix| resource.strip_prefix(prefix)).unwrap_or(resource).trim();
    let name = place.trim().trim_end_matches(':').trim();
    if name.is_empty() || mission.is_empty() {
        return None;
    }
    Some(PlaceLabel {
        key: (mission.to_owned(), objective.to_owned()),
        name: name.to_owned(),
        scu,
        resource: (!resource.is_empty()).then(|| resource.to_owned()),
    })
}

type Position = [f64; 3];
type Zone = (usize, u64);

pub(crate) type Corrections = HashMap<ObjectiveKey, String>;

fn corrections_path() -> PathBuf {
    std::env::var_os("STAR_CITIZEN_HAULING_CORRECTIONS").map_or_else(
        || crate::installation::directory().join(".dev/lieux-confirmes.tsv"),
        PathBuf::from,
    )
}

pub fn save_location_correction(objective: &Objective, name: &str) -> io::Result<()> {
    let name = name.trim();
    if [&objective.mission_id[..], &objective.objective_id[..], name]
        .iter().any(|field| field.is_empty() || field.chars().any(char::is_control))
    {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "Le nom du lieu est invalide."));
    }
    let path = corrections_path();
    if let Some(directory) = path.parent().filter(|directory| !directory.as_os_str().is_empty()) {
        fs::create_dir_all(directory)?;
    }
    let mut file = fs::OpenOptions::new().create(true).append(true).open(path)?;
    let row = format!("\n{}\t{}\t{name}\n", objective.mission_id, objective.objective_id);
    file.write_all(row.as_bytes())
}

pub(crate) fn read_corrections() -> io::Result<Corrections> {
    match fs::read_to_string(corrections_path()) {
        Ok(text) => Ok(parse_corrections(&text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Corrections::new()),
        Err(error) => Err(error),
    }
}

fn parse_corrections(text: &str) -> Corrections {
    text.lines().filter_map(|line| {
        let mut fields = line.split('\t');
        let mission = fields.next()?.trim_start_matches('\u{feff}');
        let objective = fields.next()?;
        let name = fields.next()?.trim();
        if mission.is_empty() || objective.is_empty() || name.is_empty() || fields.next().is_some() {
            return None;
        }
        Some(((mission.to_owned(), objective.to_owned()), name.to_owned()))
    }).collect()
}

#[derive(Default)]
pub(crate) struct Places {
    session: usize,
    markers: HashMap<ObjectiveKey, (Zone, Position)>,
    labels: HashMap<ObjectiveKey, BTreeSet<String>>,
    quantities: HashMap<ObjectiveKey, BTreeSet<u32>>,
    resources: HashMap<ObjectiveKey, BTreeSet<String>>,
    anchors: HashMap<Zone, Vec<(Position, String)>>,
    corrections: Corrections,
}

impl Places {
    pub(crate) fn begin_session(&mut self) {
        self.session += 1;
    }

    pub(crate) fn reset(&mut self) {
        *self = Self {
            session: self.session + 1,
            corrections: std::mem::take(&mut self.corrections),
            ..Self::default()
        };
    }

    pub(crate) fn set_corrections(&mut self, corrections: Corrections) -> bool {
        if self.corrections == corrections {
            return false;
        }
        self.corrections = corrections;
        true
    }

    pub(crate) fn add_marker(&mut self, objective: &mut Objective) -> bool {
        let key = (objective.mission_id.clone(), objective.objective_id.clone());
        objective.zone_session = self.session;
        let zone = (self.session, objective.zone_host_id);
        let position = objective.position;
        if self.markers.contains_key(&key) {
            return false;
        }
        let mut changed = false;
        if let Some(names) = self.labels.get(&key) {
            for name in names {
                changed |= add_anchor(&mut self.anchors, zone, position, name);
            }
        }
        self.markers.insert(key, (zone, position));
        changed
    }

    pub(crate) fn add_label(&mut self, label: PlaceLabel) -> bool {
        let marker = self.markers.get(&label.key);
        if let Some(&(zone, position)) = marker {
            add_anchor(&mut self.anchors, zone, position, &label.name);
        }
        let quantity_added = label.scu.is_some_and(|scu| {
            self.quantities.entry(label.key.clone()).or_default().insert(scu)
        });
        let resource_added = label.resource.is_some_and(|resource| {
            self.resources.entry(label.key.clone()).or_default().insert(resource)
        });
        let inserted = self.labels.entry(label.key).or_default().insert(label.name) || quantity_added || resource_added;
        inserted && marker.is_some()
    }

    pub(crate) fn quantity(&self, objective: &Objective) -> Option<u32> {
        let values = self.quantities.get(&(objective.mission_id.clone(), objective.objective_id.clone()))?;
        (values.len() == 1).then(|| *values.first().unwrap())
    }

    pub(crate) fn resource(&self, objective: &Objective) -> Option<&str> {
        let values = self.resources.get(&(objective.mission_id.clone(), objective.objective_id.clone()))?;
        (values.len() == 1).then(|| values.first().unwrap().as_str())
    }

    pub(crate) fn resolve(&self, objective: &Objective) -> Location {
        let key = (objective.mission_id.clone(), objective.objective_id.clone());
        if let Some(name) = self.corrections.get(&key) {
            return Location::Named(name.clone());
        }
        if let Some(names) = self.labels.get(&key) {
            return location(names.iter().map(String::as_str));
        }
        let Some((zone, _)) = self.markers.get(&key) else {
            return Location::Unknown;
        };
        let names = self.anchors.get(zone).into_iter().flatten()
            .filter(|(point, _)| *point == objective.position)
            .map(|(_, name)| name.as_str());
        match location(names) {
            Location::Unknown => catalog::resolve(objective)
                .map_or(Location::Unknown, |name| Location::Named(name.to_owned())),
            resolved => resolved,
        }
    }
}

fn add_anchor(
    anchors: &mut HashMap<Zone, Vec<(Position, String)>>,
    zone: Zone,
    position: Position,
    name: &str,
) -> bool {
    let entries = anchors.entry(zone).or_default();
    if entries.iter().any(|(point, known)| *point == position && known == name) {
        return false;
    }
    entries.push((position, name.to_owned()));
    true
}

fn location<'a>(names: impl Iterator<Item = &'a str>) -> Location {
    let mut names: Vec<_> = names.map(str::to_owned).collect();
    match names.len() {
        0 => Location::Unknown,
        1 => Location::Named(names.pop().unwrap()),
        _ => {
            names.sort_unstable();
            Location::Ambiguous(names)
        }
    }
}
