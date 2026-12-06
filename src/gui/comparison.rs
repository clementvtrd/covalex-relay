use super::{board::{Board, Line}, controls::*};
use star_citizen_hauling::{parser::{Objective, Operation}, places::Location};
use std::{
    io::{self, Read}, os::windows::process::CommandExt, path::Path, process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) const MISSION_COMBO: usize = 106;
pub(super) const OBJECTIVE_COMBO: usize = 107;
pub(super) const SCAN_BUTTON: usize = 108;
pub(super) const PLACE_COMBO: usize = 109;
pub(super) const CONFIRM_BUTTON: usize = 110;
pub(super) const CLIPBOARD_BUTTON: usize = 112;
pub(super) const IMPORT_BUTTON: usize = 116;
pub(super) const IMPORT_LABEL: &str = "Ajouter le contrat du journal ou importer depuis le mobiGlas";
pub(super) const SCAN_LABEL: &str = "Rescanner le contrat sélectionné";
pub(super) const CLIPBOARD_LABEL: &str = "Image copiée";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Source {
    Game,
    Clipboard,
    Automatic,
    Import,
}

impl Source {
    pub fn from_game(self) -> bool {
        self != Self::Clipboard
    }
}

#[derive(Clone)]
pub(super) struct Reading {
    operation: Operation,
    name: String,
    cargo: String,
    scu: Option<u32>,
    delivered: Option<u32>,
}

pub(super) struct Capture {
    title: Option<String>,
    pub readings: Vec<Reading>,
}

impl Capture {
    pub fn apply_quantities(&self, mission: &str, board: &mut Board) -> usize {
        let targets = board.targets(mission);
        targets.iter().filter(|(objective, location)| {
            let Location::Named(name) = location else { return false; };
            let matching = targets.iter().filter(|(other, other_location)| {
                other.operation == objective.operation
                    && matches!(other_location, Location::Named(place) if normalized_title(place) == normalized_title(name))
            }).count();
            matching == 1 && quantity_for(&self.readings, objective.operation, name)
                .is_some_and(|quantity| board.remember_ocr_quantity(objective, quantity))
        }).count()
    }

    pub fn localize(&mut self, board: &Board) {
        for reading in &mut self.readings {
            reading.cargo = board.french_resource(&reading.cargo).to_owned();
        }
    }

    pub fn import_plan(&self) -> io::Result<ImportPlan> {
        let invalid = || io::Error::other("Contrat incomplet ou déjà en cours de livraison. Affiche tous les objectifs d’un contrat de fret avant le premier retrait.");
        let title = self.title.as_deref().filter(|title| !normalized_title(title).is_empty()).ok_or_else(invalid)?;
        let mut stops = Vec::new();
        let mut resource = None;
        let mut total = 0u32;
        let mut pickups = 0;
        for reading in &self.readings {
            if reading.operation == Operation::Pickup {
                pickups += 1;
            } else {
                let quantity = reading.scu.filter(|&value| value > 0).ok_or_else(invalid)?;
                if reading.delivered != Some(0) || reading.cargo.is_empty() {
                    return Err(invalid());
                }
                if resource.is_some_and(|name| name != reading.cargo) {
                    return Err(io::Error::other("L’import OCR accepte une seule ressource par contrat."));
                }
                resource = Some(reading.cargo.as_str());
                total = total.checked_add(quantity).ok_or_else(invalid)?;
            }
            stops.push((reading.operation, reading.name.clone(), reading.scu));
        }
        let resource = resource.filter(|_| pickups > 0).ok_or_else(invalid)?;
        if pickups == 1 {
            if let Some((_, _, quantity)) = stops.iter_mut().find(|(operation, _, _)| *operation == Operation::Pickup) {
                *quantity = Some(total);
            }
        }
        Ok(ImportPlan { title: title.into(), resource: resource.into(), stops })
    }

    pub fn has_title(&self, expected: &str) -> bool {
        let expected = normalized_title(expected);
        !expected.is_empty() && self.title.as_deref().map(normalized_title).as_deref() == Some(&expected)
    }

    pub fn matches_contract(&self, accepted_title: &str, targets: &[Target], board: &Board) -> bool {
        if !self.has_title(accepted_title) {
            return false;
        }
        if [Operation::Pickup, Operation::Dropoff].into_iter().any(|operation| {
            let count = targets.iter().filter(|(objective, _)| objective.operation == operation).count();
            count == 0 || count != self.readings.iter().filter(|reading| reading.operation == operation).count()
        }) {
            return false;
        }
        // Contract titles repeat. Corroborate the screen with a known place or SCU total.
        targets.iter().any(|(objective, location)| self.readings.iter().any(|reading| {
            if reading.operation != objective.operation {
                return false;
            }
            match (board.quantity(objective), reading.scu) {
                (Some(expected), Some(scanned)) => expected == scanned,
                _ => matches!(location, Location::Named(name) if normalized_title(name) == normalized_title(&reading.name)),
            }
        }))
    }
}

fn quantity_for(readings: &[Reading], operation: Operation, name: &str) -> Option<u32> {
    let name = normalized_title(name);
    if name.is_empty() { return None; }
    let mut matching = readings.iter().filter(|reading| {
        reading.operation == operation && normalized_title(&reading.name) == name
    });
    let quantity = matching.next()?.scu.filter(|&quantity| quantity > 0)?;
    matching.next().is_none().then_some(quantity)
}

pub(super) struct ImportPlan {
    pub title: String,
    pub resource: String,
    pub stops: Vec<(Operation, String, Option<u32>)>,
}

fn normalized_title(text: &str) -> String {
    let mut tag = false;
    text.chars().flat_map(char::to_lowercase).filter_map(|character| {
        match character {
            '<' => { tag = true; None }
            '>' => { tag = false; None }
            _ if tag => None,
            'é' | 'è' | 'ê' | 'ë' => Some('e'),
            'à' | 'â' | 'ä' => Some('a'),
            'î' | 'ï' => Some('i'),
            'ô' | 'ö' => Some('o'),
            'ù' | 'û' | 'ü' => Some('u'),
            'ç' => Some('c'),
            letter if letter.is_alphanumeric() => Some(letter),
            _ => None,
        }
    }).collect()
}

pub(super) type Target = (Objective, Location);

#[derive(Default)]
pub(super) struct Comparison {
    pub source: Option<Source>,
    pub missions: Vec<(String, String)>,
    pub mission: Option<String>,
    pub targets: Vec<Target>,
    pub objective: Option<usize>,
    pub readings: Vec<Reading>,
    pub readings_for: Option<String>,
    pub notice: Option<String>,
    pub import: Option<ImportPlan>,
    pub historical: bool,
}

impl Comparison {
    pub fn confirmed_quantity(&self, objective: &Objective, name: &str) -> Option<u32> {
        if self.readings_for.as_ref() != Some(&objective.mission_id) {
            return None;
        }
        if self.targets.iter().any(|(other, location)| {
            other.objective_id != objective.objective_id && other.operation == objective.operation
                && matches!(location, Location::Named(place) if normalized_title(place) == normalized_title(name))
        }) {
            return None;
        }
        quantity_for(&self.readings, objective.operation, name)
    }

    pub fn target(&self) -> Option<&Target> {
        self.targets.get(self.objective?)
    }

    pub fn content(&self, board: &Board) -> Vec<Line> {
        if self.historical {
            let mut lines = vec![Line::Lead("Contrat du journal".into(),
                "Vérifie que le contrat est encore actif en jeu, puis clique sur + pour l’ajouter au suivi.".into())];
            lines.extend(self.targets.iter().map(|(objective, location)| {
                Line::Objective(objective.operation, location_label(location), None)
            }));
            return lines;
        }
        if let Some(plan) = &self.import {
            let mut lines = vec![
                Line::Lead(plan.title.clone(), "Vérifie tous les objectifs, puis clique de nouveau sur l’icône d’import pour ajouter le contrat.".into()),
                Line::Detail(plan.resource.clone()),
            ];
            lines.extend(plan.stops.iter().map(|(operation, name, scu)| {
                let label = scu.map_or_else(|| name.clone(), |scu| format!("{name} · {scu} SCU"));
                Line::Objective(*operation, label, None)
            }));
            return lines;
        }
        let mut lines = vec![Line::Lead(
            "Lecture du mobiGlas".into(),
            "Vérifie le lieu proposé pour l’objectif sélectionné.".into(),
        )];
        if self.missions.is_empty() {
            lines.push(Line::Detail("Ouvre un contrat de fret dans le mobiGlas, puis clique sur l’icône d’import pour l’ajouter.".into()));
        } else if self.mission.is_none() {
            lines.push(Line::Detail("Choisis le contrat ouvert dans le mobiGlas, puis clique sur l’icône de capture à côté de la liste.".into()));
        }
        if let Some((objective, location)) = self.target() {
            lines.push(Line::Detail(format!("Lieu affiché · {}", location_label(location))));
            let cargo = board.cargo_label(objective);
            let cargo = board.quantity(objective).map_or_else(
                || cargo.to_owned(),
                |scu| format!("{cargo} · {scu} SCU"),
            );
            lines.push(Line::Detail(format!("Cargaison du contrat · {cargo}")));
        }
        if self.source.is_some() {
            lines.push(Line::Detail("Lecture de la capture en cours…".into()));
        } else if let Some(notice) = &self.notice {
            lines.push(Line::Detail(notice.clone()));
        }
        if self.readings.is_empty() && self.source.is_none() {
            lines.push(Line::Detail("Si la capture directe échoue, cadre « Objectifs principaux » avec Windows + Maj + S, puis clique sur « Image copiée ».".into()));
        }
        for reading in &self.readings {
            lines.push(Line::Objective(reading.operation, reading.name.clone(), None));
            if let Some(scu) = reading.scu {
                lines.push(Line::Detail(format!("Lu dans le mobiGlas · {scu} SCU · {}", reading.cargo)));
            }
        }
        lines
    }

    fn place_choices(&self) -> (Vec<String>, Option<usize>) {
        let Some((objective, _)) = self.target() else { return (Vec::new(), None); };
        let mut names: Vec<_> = self.readings.iter()
            .filter(|reading| reading.operation == objective.operation)
            .map(|reading| reading.name.clone())
            .collect();
        names.sort();
        names.dedup();
        let same_operation = self.targets.iter().filter(|(other, _)| other.operation == objective.operation).count();
        let selection = (names.len() == 1 && same_operation == 1).then_some(0);
        (names, selection)
    }

    pub fn snapshot(&self) -> Form {
        let mut missions = vec!["Choisir un contrat".to_string()];
        missions.extend(self.missions.iter().map(|(_, label)| label.clone()));
        let selected_mission = self.mission.as_ref().and_then(|current| {
            self.missions.iter().position(|(id, _)| id == current)
        }).map_or(0, |index| index + 1);
        let mut objectives = vec!["Choisir un objectif".to_string()];
        objectives.extend(self.targets.iter().map(|(objective, location)| {
            let operation = match objective.operation {
                Operation::Pickup => "Retrait",
                Operation::Dropoff => "Dépôt",
            };
            let index = objective.objective_id.rsplit('_').next().unwrap_or(&objective.objective_id);
            format!("{operation} {index} · {}", location_label(location))
        }));
        let (places, selected_place) = self.place_choices();
        Form { missions, selected_mission, objectives, selected_objective: self.objective.map_or(0, |index| index + 1), places, selected_place, busy: self.source.is_some(), import_pending: self.import.is_some(), historical: self.historical }
    }
}

fn location_label(location: &Location) -> String {
    match location {
        Location::Unknown => "Lieu inconnu".into(),
        Location::Named(name) => name.clone(),
        Location::Ambiguous(names) => format!("Lieu ambigu ({})", names.join(" / ")),
    }
}

pub(super) struct Form {
    missions: Vec<String>,
    selected_mission: usize,
    objectives: Vec<String>,
    selected_objective: usize,
    places: Vec<String>,
    selected_place: Option<usize>,
    busy: bool,
    import_pending: bool,
    historical: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    pub mission: Handle,
    pub objective: Handle,
    pub scan: Handle,
    pub clipboard: Handle,
    pub import: Handle,
    pub place: Handle,
    pub confirm: Handle,
    labels: [Handle; 3],
}

impl Controls {
    pub fn create(window: Handle) -> io::Result<Self> {
        const WS_TABSTOP: u32 = 0x0001_0000;
        const WS_VSCROLL: u32 = 0x0020_0000;
        const DROPDOWN_LIST: u32 = WS_TABSTOP | WS_VSCROLL | 3 | 0x0010 | 0x0200;
        const EDITABLE_DROPDOWN: u32 = WS_TABSTOP | WS_VSCROLL | 2 | 0x40 | 0x0010 | 0x0200;
        const OWNER_DRAW_BUTTON: u32 = WS_TABSTOP | 0x000b;
        Ok(Self {
            mission: create_control(window, MISSION_COMBO, "COMBOBOX", "", DROPDOWN_LIST, 0)?,
            objective: create_control(window, OBJECTIVE_COMBO, "COMBOBOX", "", DROPDOWN_LIST, 0)?,
            scan: create_control(window, SCAN_BUTTON, "BUTTON", SCAN_LABEL, OWNER_DRAW_BUTTON, 0)?,
            clipboard: create_control(window, CLIPBOARD_BUTTON, "BUTTON", CLIPBOARD_LABEL, OWNER_DRAW_BUTTON, 0)?,
            import: create_control(window, IMPORT_BUTTON, "BUTTON", IMPORT_LABEL, OWNER_DRAW_BUTTON, 0)?,
            place: create_control(window, PLACE_COMBO, "COMBOBOX", "", EDITABLE_DROPDOWN, 0)?,
            confirm: create_control(window, CONFIRM_BUTTON, "BUTTON", "Confirmer le lieu", OWNER_DRAW_BUTTON, 0)?,
            labels: [
                create_control(window, 113, "STATIC", "Contrat", 0, 0)?,
                create_control(window, 114, "STATIC", "Objectif", 0, 0)?,
                create_control(window, 115, "STATIC", "Lieu vérifié", 0, 0)?,
            ],
        })
    }

    pub fn fields(self) -> impl Iterator<Item = Handle> {
        [self.mission, self.objective, self.scan, self.clipboard, self.import, self.place, self.confirm]
            .into_iter().chain(self.labels)
    }

    pub fn actions(self) -> [Handle; 3] {
        [self.clipboard, self.confirm, self.import]
    }

    pub fn show(self, showing: bool) {
        // The parent window owns these child controls.
        unsafe {
            for control in self.fields() {
                ShowWindow(control, if showing { 5 } else { 0 });
            }
        }
    }

    pub fn layout(self, window: Handle) {
        let mut rect = Rect::default();
        // Combo box heights include their drop-down lists. The closed controls are one row high.
        unsafe {
            GetClientRect(window, &mut rect);
            let width = (rect.right - 32).max(0);
            for (index, (label, field)) in self.labels.into_iter()
                .zip([self.mission, self.objective, self.place]).enumerate()
            {
                let top = CONTENT_TOP + index as i32 * 30;
                MoveWindow(label, 14, top + 5, 87, 24, 1);
                let scan_space = if index == 0 { 34 } else { 0 };
                MoveWindow(field, 106, top, (width - 94 - scan_space).max(0), 205, 1);
            }
            MoveWindow(self.scan, rect.right - 49, CONTENT_TOP, 28, 27, 1);
        }
    }

    pub fn render(self, form: Form) {
        combo_items(self.mission, &form.missions, Some(form.selected_mission));
        combo_items(self.objective, &form.objectives, Some(form.selected_objective));
        combo_items(self.place, &form.places, form.selected_place);
        const CB_SETCUEBANNER: u32 = 0x1703;
        // The editable combo box copies this cue text during the synchronous call.
        unsafe {
            SendMessageW(self.place, CB_SETCUEBANNER, 0, wide("Lieu vérifié à saisir ou choisir").as_ptr() as isize);
            EnableWindow(self.mission, i32::from(!form.busy && form.missions.len() > 1));
            EnableWindow(self.objective, i32::from(!form.busy && form.objectives.len() > 1));
            EnableWindow(self.scan, i32::from(!form.busy && !form.historical && form.selected_mission != 0));
            EnableWindow(self.clipboard, i32::from(!form.busy && !form.historical));
            EnableWindow(self.import, i32::from(!form.busy));
            EnableWindow(self.place, i32::from(!form.busy && !form.historical && !form.import_pending && form.selected_objective != 0));
            EnableWindow(self.confirm, i32::from(!form.busy && !form.historical && !form.import_pending && form.selected_objective != 0));
        }
    }
}

pub(super) fn read_capture(source: Source, include_title: bool) -> io::Result<Capture> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let system = std::env::var_os("SystemRoot").ok_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "Le dossier système Windows est introuvable.")
    })?;
    let powershell = Path::new(&system).join("System32/WindowsPowerShell/v1.0/powershell.exe");
    let project = star_citizen_hauling::installation::directory();
    let script = project.join("scripts/ocr-mobiglas.ps1");
    let temp = project.join(".dev/temp");
    std::fs::create_dir_all(&temp)?;
    let mut command = Command::new(powershell);
    command.args(["-NoProfile", "-NonInteractive", "-STA", "-File"])
        .arg(script)
        .arg("-PourInterface")
        .env("TEMP", &temp)
        .env("TMP", &temp)
        .creation_flags(CREATE_NO_WINDOW);
    if source.from_game() {
        command.arg("-CapturerJeu");
    }
    if include_title {
        command.arg("-Acceptation");
    }
    // The overlay detaches its console, so the worker must own all standard handles.
    let mut child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
        .spawn().map_err(|error| io::Error::new(error.kind(), format!("Impossible de démarrer l’OCR · {error}")))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= Duration::from_secs(6) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::other("La lecture de la capture a expiré."));
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    if !status.success() {
        return Err(io::Error::other("Capture illisible. Utilise « Image copiée » après une capture manuelle."));
    }
    let mut output = Vec::new();
    child.stdout.ok_or_else(|| io::Error::other("Sortie OCR indisponible."))?.read_to_end(&mut output)?;
    parse_readings(&output)
}

fn parse_readings(bytes: &[u8]) -> io::Result<Capture> {
    let text = std::str::from_utf8(bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if let Some(message) = text.lines().find_map(|line| line.strip_prefix("error\t")) {
        return Err(io::Error::other(message.to_owned()));
    }
    let title = text.lines().find_map(|line| line.strip_prefix("title\t")).map(str::to_owned);
    let readings: Vec<_> = text.lines().filter_map(|line| {
        let mut fields = line.splitn(5, '\t');
        let operation = match fields.next()? {
            "pickup" => Operation::Pickup,
            "dropoff" => Operation::Dropoff,
            _ => return None,
        };
        let name = fields.next()?.trim();
        let quantity = fields.next()?.trim();
        let resource = fields.next()?.trim();
        if name.is_empty() {
            return None;
        }
        let delivered = fields.next().and_then(|value| value.trim().parse().ok());
        Some(Reading {
            operation, name: name.into(), cargo: resource.into(),
            scu: quantity.parse().ok(), delivered,
        })
    }).collect();
    if readings.is_empty() {
        return Err(io::Error::other("Aucun objectif reconnu dans la capture."));
    }
    Ok(Capture { title, readings })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_names_and_quantities_from_the_worker() {
        let capture = parse_readings("title\tDÉBUTANT - Direct STELLAIRE MOYEN [SP]\r\npickup\tEverus Harbor\t\t\r\ndropoff\tFaithful Dream Station\t93\tQuartz (Brut)\r\n".as_bytes()).unwrap();
        let readings = capture.readings;
        assert_eq!(capture.title.as_deref(), Some("DÉBUTANT - Direct STELLAIRE MOYEN [SP]"));
        assert_eq!(readings.len(), 2);
        assert_eq!(readings[0].operation, Operation::Pickup);
        assert_eq!(readings[1].cargo, "Quartz (Brut)");
        assert!(parse_readings(b"sortie non reconnue").is_err());
        let mut capture = parse_readings(b"dropoff\tHUR-L1 Green Glade Station\t81\tCopper (Ore)\t0").unwrap();
        capture.localize(&Board::default());
        assert_eq!(capture.readings[0].cargo, "Cuivre (Brut)");
    }

    #[test]
    fn rescan_moves_a_direct_contract_into_the_capacity_route() {
        use star_citizen_hauling::watch::Event;
        let mut board = Board::default();
        board.capacity = std::num::NonZeroU32::new(120);
        for (operation, id, place) in [
            (Operation::Pickup, "pickup_1", "Everus Harbor"),
            (Operation::Dropoff, "dropoff_1", "HUR-L1 Green Glade Station"),
        ] {
            board.observe(Event::Objective(Objective {
                timestamp: String::new(), mission_id: "copper".into(), objective_id: id.into(),
                contract: "HaulCargo_AToB_RawOre_Copper_Stanton1_SupplyGrade".into(),
                contract_definition_id: String::new(), operation, zone_host_id: 1,
                zone_session: 0, position: [1.0, 2.0, 3.0],
            }, Location::Named(place.into())));
        }
        assert!(board.route_content().contains(&Line::Place("Objectifs à planifier".into())));
        let wrong = parse_readings(b"dropoff\tPort Tressler\t81\tCopper (Ore)\t0").unwrap();
        assert_eq!(wrong.apply_quantities("copper", &mut board), 0);
        let capture = parse_readings(b"dropoff\tHUR-L1 Green Glade Station\t81\tCopper (Ore)\t0").unwrap();
        assert_eq!(capture.apply_quantities("copper", &mut board), 1);
        let route = board.route_content();
        assert!(!route.contains(&Line::Place("Objectifs à planifier".into())));
        let stops: Vec<_> = route.iter().filter_map(|line| match line {
            Line::Stop(_, name, _) => Some(name.as_str()),
            _ => None,
        }).collect();
        assert_eq!(stops, ["Everus Harbor", "HUR-L1 Green Glade Station"]);
        board.observe(Event::QuantityUpdated(("copper".into(), "dropoff_1".into()), Some(80)));
        assert_eq!(capture.apply_quantities("copper", &mut board), 0);
        assert_eq!(board.quantity(&board.targets("copper")[0].0), Some(80));
    }

    #[test]
    fn import_adds_a_complete_contract_once_and_rejects_deliveries_in_progress() {
        let screen = b"title\tDirect freight\npickup\tEverus Harbor\t\t\t\ndropoff\tFaithful Dream Station\t93\tQuartz\t0\n";
        let capture = parse_readings(screen).unwrap();
        let mut board = Board::default();
        board.capacity = std::num::NonZeroU32::new(120);
        assert!(board.missions().is_empty());
        let mission = board.import_contract(capture.import_plan().unwrap()).unwrap();
        let targets = board.targets(&mission);
        assert_eq!(targets.len(), 2);
        assert!(targets.iter().all(|(objective, _)| board.quantity(objective) == Some(93)));
        assert!(board.route_content().iter().any(|line| matches!(line, Line::Stop(_, name, _) if name == "Faithful Dream Station")));
        assert!(board.import_contract(capture.import_plan().unwrap()).is_none());
        let partial = b"title\tDirect freight\npickup\tEverus Harbor\t\t\t\ndropoff\tFaithful Dream Station\t93\tQuartz\t20\n";
        assert!(parse_readings(partial).unwrap().import_plan().is_err());
    }

    #[test]
    fn all_tabs_use_translated_cargo_and_the_confirmed_location() {
        use star_citizen_hauling::watch::Event;
        let ini = "items_commodities_quartz_raw=Quartz (Brut)\n";
        let resources = crate::resources::Resources::read(ini.as_bytes()).unwrap();
        let mut board = Board::with_resources(resources);
        let mut pickup = Objective {
            timestamp: String::new(), mission_id: "mission".into(),
            objective_id: "pickup_1".into(), contract: "HaulCargo_AToB_RawOre_Quartz_Stanton1_SupplyGrade".into(),
            contract_definition_id: String::new(), operation: Operation::Pickup, zone_host_id: 1,
            zone_session: 0, position: [1.0, 2.0, 3.0],
        };
        board.observe(Event::Objective(pickup.clone(), Location::Named("Everus Harbor".into())));
        board.observe(Event::QuantityUpdated(("mission".into(), "pickup_1".into()), Some(93)));
        pickup.objective_id = "dropoff_1".into();
        pickup.operation = Operation::Dropoff;
        board.observe(Event::Objective(pickup.clone(), Location::Unknown));
        board.observe(Event::QuantityUpdated(("mission".into(), "dropoff_1".into()), Some(93)));
        let capture = parse_readings(b"dropoff\tFaithful Dream Station\t93\tQuartz OCR\n").unwrap();
        let mut comparison = Comparison {
            mission: Some("mission".into()), missions: board.missions(), targets: board.targets("mission"),
            objective: Some(0), readings: capture.readings, ..Comparison::default()
        };
        let name = comparison.place_choices().0.pop().unwrap();
        assert!(comparison.content(&board).contains(&Line::Detail("Lieu affiché · Lieu inconnu".into())));
        board.observe(Event::LocationUpdated(pickup, Location::Named(name.clone())));
        comparison.targets = board.targets("mission");
        assert!(comparison.content(&board).contains(&Line::Detail(format!("Lieu affiché · {name}"))));
        assert!(comparison.content(&board).contains(&Line::Detail("Cargaison du contrat · Quartz (Brut) · 93 SCU".into())));
        assert!(board.content().contains(&Line::Place(name.clone())));
        assert!(board.content().iter().any(|line| matches!(line, Line::Objective(Operation::Dropoff, label, _) if label.contains("Quartz (Brut)"))));
        for capacity in [None, std::num::NonZeroU32::new(120)] {
            board.capacity = capacity;
            let route = board.route_content();
            assert!(route.iter().any(|line| matches!(line, Line::Stop(_, stop, _) if stop == &name)));
            assert!(route.iter().any(|line| matches!(line, Line::Objective(Operation::Dropoff, label, _) if label.contains("Quartz (Brut)"))));
        }
    }

    #[test]
    fn automatic_capture_requires_a_matching_title_and_corroborating_objectives() {
        let capture = parse_readings("title\tDébutant [SP]\npickup\tEverus Harbor\t\t\ndropoff\tFaithful Dream Station\t93\tQuartz\n".as_bytes()).unwrap();
        let target = |operation, location| (Objective {
            timestamp: String::new(), mission_id: "mission".into(),
            objective_id: format!("{operation:?}"), contract: "HaulCargo_Test".into(),
            contract_definition_id: String::new(), operation, zone_host_id: 1,
            zone_session: 0, position: [1.0, 2.0, 3.0],
        }, location);
        let board = super::super::board::Board::default();
        let mut targets = [
            target(Operation::Pickup, Location::Named("Everus Harbor".into())),
            target(Operation::Dropoff, Location::Unknown),
        ];
        let title = "DÉBUTANT <EM4>[SP]</EM4>";
        assert!(capture.matches_contract(title, &targets, &board));
        assert!(!capture.matches_contract("Autre contrat", &targets, &board));
        assert!(!capture.matches_contract(title, &targets[..1], &board));
        targets[0].1 = Location::Named("Port Tressler".into());
        assert!(!capture.matches_contract(title, &targets, &board));
    }
}
