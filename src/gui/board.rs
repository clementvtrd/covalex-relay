use star_citizen_hauling::{
    cargo::{self, CargoInput, CargoPlan},
    parser::{Objective, Operation},
    places::Location,
    route::plan_remaining,
    watch::Event,
};
use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Line {
    Status(String),
    Lead(String, String),
    Place(String),
    Stop(usize, String, Vec<StopAction>),
    Objective(Operation, String, Option<String>),
    Detail(String),
    Gap,
}

pub(super) type ObjectiveKey = (String, String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct StopAction {
    key: ObjectiveKey,
    transfer: Option<(u32, u32, Operation)>,
}

pub(super) struct Board {
    pub status: String,
    objectives: BTreeMap<ObjectiveKey, (Objective, Location)>,
    completed: BTreeSet<ObjectiveKey>,
    ended: BTreeSet<String>,
    quantities: BTreeMap<ObjectiveKey, u32>,
    ocr_quantities: BTreeMap<ObjectiveKey, u32>,
    objective_resources: BTreeMap<ObjectiveKey, String>,
    done_scu: BTreeMap<ObjectiveKey, u32>,
    imported: BTreeMap<String, (String, String)>,
    pub capacity: Option<NonZeroU32>,
    pub capacity_notice: Option<String>,
    resources: crate::resources::Resources,
}

impl Default for Board {
    fn default() -> Self {
        Self { status: "Ouverture du journal…".into(), objectives: BTreeMap::new(),
            completed: BTreeSet::new(), ended: BTreeSet::new(), quantities: BTreeMap::new(),
            ocr_quantities: BTreeMap::new(), objective_resources: BTreeMap::new(),
            done_scu: BTreeMap::new(), imported: BTreeMap::new(),
            capacity: None, capacity_notice: None, resources: Default::default() }
    }
}

impl Board {
    pub(super) fn with_resources(resources: crate::resources::Resources) -> Self {
        Self { resources, capacity: crate::capacity::load(), ..Self::default() }
    }

    pub(super) fn french_resource<'a>(&'a self, label: &'a str) -> &'a str {
        self.resources.french_label(label)
    }

    pub(super) fn cargo_label<'a>(&'a self, objective: &'a Objective) -> &'a str {
        if let Some((_, resource)) = self.imported.get(&objective.mission_id) {
            return resource;
        }
        self.resources.objective_name(objective, self.objective_resources.get(&key(objective)).map(String::as_str))
            .unwrap_or_else(|| objective.contract.strip_prefix("HaulCargo_").unwrap_or(&objective.contract))
    }

    pub(super) fn missions(&self) -> Vec<(String, String)> {
        self.objectives.values().map(|(objective, _)| {
            let id = objective.mission_id.clone();
            let short: String = id.chars().take(8).collect();
            let contract = self.imported.get(&id).map_or_else(
                || self.resources.name(&objective.contract).unwrap_or_else(|| self.cargo_label(objective)),
                |(title, _)| title,
            );
            (id, format!("[{short}] {contract}"))
        }).collect::<BTreeMap<_, _>>().into_iter().collect()
    }

    pub(super) fn targets(&self, mission: &str) -> Vec<super::comparison::Target> {
        self.objectives.values().filter(|(objective, _)| objective.mission_id == mission)
            .cloned().collect()
    }

    pub(super) fn quantity(&self, objective: &Objective) -> Option<u32> {
        let key = key(objective);
        self.quantities.get(&key).or_else(|| self.ocr_quantities.get(&key)).copied()
    }

    pub(super) fn remember_ocr_quantity(&mut self, objective: &Objective, quantity: u32) -> bool {
        let key = key(objective);
        if self.objectives.contains_key(&key) && !self.quantities.contains_key(&key)
            && self.ocr_quantities.get(&key) != Some(&quantity)
        {
            self.ocr_quantities.insert(key, quantity);
            return true;
        }
        false
    }

    pub(super) fn is_imported(&self, objective: &Objective) -> bool {
        self.imported.contains_key(&objective.mission_id)
    }

    pub(super) fn import_contract(&mut self, plan: super::comparison::ImportPlan) -> Option<String> {
        let duplicate = self.missions().iter().any(|(mission, _)| {
            let mut existing = self.targets(mission);
            plan.stops.len() == existing.len() && plan.stops.iter().all(|(operation, name, scu)| {
                let index = existing.iter().position(|(objective, location)| {
                    *operation == objective.operation
                        && matches!(location, Location::Named(place) if place.eq_ignore_ascii_case(name))
                        && self.cargo_label(objective).eq_ignore_ascii_case(&plan.resource)
                        && scu.zip(self.quantity(objective)).is_none_or(|(scanned, current)| scanned == current)
                });
                index.is_some_and(|index| { existing.swap_remove(index); true })
            })
        });
        if duplicate {
            return None;
        }
        let mission = format!("ocr-{:04}", self.imported.len() + 1);
        self.imported.insert(mission.clone(), (plan.title, plan.resource));
        for (index, (operation, name, scu)) in plan.stops.into_iter().enumerate() {
            let objective = Objective {
                timestamp: String::new(), mission_id: mission.clone(), objective_id: (index + 1).to_string(),
                contract: String::new(), contract_definition_id: String::new(), operation,
                zone_host_id: 0, zone_session: 0, position: [0.0; 3],
            };
            let key = key(&objective);
            self.observe(Event::Objective(objective, Location::Named(name)));
            if scu.is_some() {
                self.observe(Event::QuantityUpdated(key, scu));
            }
        }
        Some(mission)
    }

    pub(super) fn observe(&mut self, event: Event) -> bool {
        let status = match event {
            Event::Started | Event::Reopened => "En direct",
            Event::Reset => "En direct · journal réinitialisé",
            Event::Unavailable(_) => "Journal indisponible · reconnexion",
            Event::OversizedLine | Event::ContractAccepted { .. } | Event::History(_) => return false,
            Event::ContractEnded(mission) => {
                let count = self.objectives.len();
                self.objectives.retain(|(id, _), _| id != &mission);
                self.completed.retain(|(id, _)| id != &mission);
                self.quantities.retain(|(id, _), _| id != &mission);
                self.ocr_quantities.retain(|(id, _), _| id != &mission);
                self.objective_resources.retain(|(id, _), _| id != &mission);
                self.done_scu.retain(|(id, _), _| id != &mission);
                self.ended.insert(mission);
                return self.objectives.len() != count;
            }
            Event::QuantityUpdated(key, quantity) => {
                if self.ended.contains(&key.0) {
                    return false;
                }
                self.ocr_quantities.remove(&key);
                if let Some(quantity) = quantity {
                    self.quantities.insert(key, quantity);
                } else {
                    self.quantities.remove(&key);
                }
                return true;
            }
            Event::ResourceUpdated(key, resource) => {
                if self.ended.contains(&key.0) {
                    return false;
                }
                if let Some(resource) = resource {
                    self.objective_resources.insert(key, resource);
                } else {
                    self.objective_resources.remove(&key);
                }
                return true;
            }
            Event::Objective(objective, location) | Event::LocationUpdated(objective, location) => {
                if self.ended.contains(&objective.mission_id) {
                    return false;
                }
                let key = (objective.mission_id.clone(), objective.objective_id.clone());
                self.objectives.insert(key, (objective, location));
                return true;
            }
        };
        if status == self.status {
            return false;
        }
        self.status = status.into();
        false
    }

    pub(super) fn status_line(&self) -> String {
        let missions: BTreeSet<_> = self.objectives.keys().map(|(mission, _)| mission).collect();
        if missions.is_empty() {
            self.status.clone()
        } else {
            let status = &self.status;
            let count = missions.len();
            if count == 1 {
                format!("{status}  ·  1 contrat détecté")
            } else {
                format!("{status}  ·  {count} contrats détectés")
            }
        }
    }

    pub(super) fn content(&self) -> Vec<Line> {
        if self.objectives.is_empty() {
            return vec![Line::Lead(
                "En attente d’un contrat".into(),
                "Accepte un contrat Covalex dans le mobiGlas. Ses retraits et dépôts apparaîtront ici.".into(),
            )];
        }

        let mut named = BTreeMap::<&str, Vec<&Objective>>::new();
        let mut unresolved = Vec::new();
        for (objective, location) in self.objectives.values() {
            match location {
                Location::Named(name) => named.entry(name).or_default().push(objective),
                _ => unresolved.push((objective, location)),
            }
        }

        let pickups = self.objectives.values().filter(|(objective, _)| objective.operation == Operation::Pickup).count();
        let dropoffs = self.objectives.len() - pickups;
        let mut overview = format!("{}  ·  {}", count_label(pickups, "retrait"), count_label(dropoffs, "dépôt"));
        if !unresolved.is_empty() {
            let count = unresolved.len();
            overview.push_str(&format!("  ·  {count} à identifier"));
        }
        let mut lines = vec![Line::Lead("Objectifs par lieu".into(), overview)];
        for (name, objectives) in named {
            lines.push(Line::Place(name.to_owned()));
            for operation in [Operation::Pickup, Operation::Dropoff] {
                for objective in objectives.iter().filter(|item| item.operation == operation) {
                    lines.push(self.objective_line(objective));
                }
            }
            lines.push(Line::Gap);
        }
        if !unresolved.is_empty() {
            lines.push(Line::Place("Lieux à identifier".into()));
            for (objective, location) in unresolved {
                lines.push(self.objective_line(objective));
                let detail = if let Location::Ambiguous(names) = location {
                    format!("Lieu ambigu · {}", names.join(" / "))
                } else {
                    let [x, y, z] = objective.position;
                    format!("Lieu inconnu · [{x:.1}, {y:.1}, {z:.1}]")
                };
                lines.push(Line::Detail(detail));
            }
        }
        lines
    }

    pub(super) fn route_content(&self) -> Vec<Line> {
        if let Some(capacity) = self.capacity {
            return self.cargo_content(capacity);
        }
        let route = plan_remaining(
            self.objectives.values().map(|(objective, location)| (objective, location.clone())),
            |objective| self.completed.contains(&(objective.mission_id.clone(), objective.objective_id.clone())),
        );
        let mut lines = vec![Line::Detail("Capacité non renseignée · saisis une valeur en SCU dans la barre.".into())];
        if let Some(notice) = &self.capacity_notice {
            lines.push(Line::Detail(notice.clone()));
        }
        if route.stops.is_empty() && !self.completed.is_empty() && route.incomplete_contracts == 0 {
            lines.push(Line::Lead(
                "Itinéraire terminé".into(),
                "Tous les arrêts affichés ont été retirés du parcours.".into(),
            ));
        } else if route.stops.is_empty() {
            lines.push(Line::Lead(
                "Itinéraire en attente".into(),
                "Un retrait et un dépôt du même contrat suffisent pour calculer les premiers arrêts.".into(),
            ));
        } else {
            let count = route.stops.len();
            let summary = if route.unresolved_stops > 0 {
                format!("Estimation · {} sans nom confirmé", count_label(route.unresolved_stops, "arrêt"))
            } else if route.optimal {
                "Minimum calculé pour les objectifs détectés".to_owned()
            } else {
                "Parcours proposé · minimum non confirmé".to_owned()
            };
            lines.push(Line::Lead(count_label(count, "arrêt"), summary));
            lines.push(Line::Detail("Clique sur le nom d’un arrêt pour le retirer du parcours.".into()));
        }
        if route.incomplete_contracts > 0 {
            lines.push(Line::Detail(format!("{} contrat(s) en attente de retraits ou de dépôts.", route.incomplete_contracts)));
        }
        for (index, stop) in route.stops.into_iter().enumerate() {
            let keys = stop.actions.iter().map(|objective| {
                StopAction { key: key(objective), transfer: None }
            }).collect();
            lines.push(Line::Stop(index + 1, stop.name, keys));
            lines.extend(stop.actions.into_iter().map(|objective| self.objective_line(objective)));
            lines.push(Line::Gap);
        }
        lines
    }

    fn cargo_plan(&self, capacity: NonZeroU32) -> CargoPlan<'_> {
        let inputs = self.objectives.iter().map(|(key, (objective, location))| CargoInput {
            objective, location: location.clone(), quantity: self.quantity(objective),
            completed: self.completed.contains(key), done_scu: self.done_scu.get(key).copied().unwrap_or(0),
        });
        cargo::plan(inputs, capacity)
    }

    fn cargo_content(&self, capacity: NonZeroU32) -> Vec<Line> {
        let route = self.cargo_plan(capacity);
        let total = route.stops.len();
        let summary = format!("Soute · {}/{capacity} SCU", route.load());
        let heading = if total > 0 { count_label(total, "arrêt") } else { "Capacité de la soute".into() };
        let mut lines = vec![Line::Lead(heading, summary)];
        if let Some(notice) = &self.capacity_notice {
            lines.push(Line::Detail(notice.clone()));
        }
        if route.waiting_contracts != 0 {
            lines.push(Line::Detail(format!(
                "{} en attente de quantités ou d’une répartition confirmée.",
                count_label(route.waiting_contracts, "contrat"),
            )));
        }
        if route.blocked {
            lines.push(Line::Detail("Le chargement actuel dépasse la capacité ou son volume est incertain.".into()));
        } else if route.limited {
            lines.push(Line::Detail("Parcours partiel · la suite sera recalculée après les premiers arrêts.".into()));
        } else if total > 0 && !route.optimal {
            lines.push(Line::Detail("Rotations proposées selon la capacité de la soute.".into()));
        } else if total == 0 && route.waiting_contracts == 0 {
            lines.push(Line::Detail("Aucun chargement à planifier.".into()));
        }
        for (index, stop) in route.stops.into_iter().enumerate() {
            let actions = stop.actions.iter().map(|action| StopAction {
                key: key(action.objective),
                transfer: Some((action.scu, action.total, action.objective.operation)),
            }).collect();
            lines.push(Line::Stop(index + 1, stop.name, actions));
            lines.extend(stop.actions.into_iter().map(|action| self.objective_with_scu(action.objective, Some(action.scu))));
            lines.push(Line::Detail(format!("Soute après cet arrêt · {}/{capacity} SCU", stop.load_after)));
            lines.push(Line::Gap);
        }
        if !route.waiting_missions.is_empty() || (route.blocked && total == 0) {
            lines.push(Line::Place("Objectifs à planifier".into()));
            lines.push(Line::Detail("Reprends ces objectifs dans le mobiGlas pour vérifier les quantités et les lieux de retrait.".into()));
            for operation in [Operation::Pickup, Operation::Dropoff] {
                for (key, (objective, location)) in &self.objectives {
                    let waiting = route.waiting_missions.contains(&objective.mission_id.as_str());
                    if objective.operation != operation || self.completed.contains(key)
                        || !(waiting || (route.blocked && total == 0))
                    {
                        continue;
                    }
                    let place = match location {
                        Location::Named(name) => name.as_str(),
                        Location::Ambiguous(_) => "Lieu ambigu",
                        Location::Unknown => "Lieu inconnu",
                    };
                    lines.push(Line::Detail(place.into()));
                    lines.push(self.objective_line(objective));
                }
            }
        }
        lines
    }

    pub(super) fn complete_stop(&mut self, actions: Vec<StopAction>) {
        self.capacity_notice = None;
        let Some(capacity) = self.capacity else {
            let mut completed = self.completed.clone();
            for action in actions {
                let Some((objective, _)) = self.objectives.get(&action.key) else { return; };
                if objective.operation == Operation::Dropoff && self.objectives.iter().any(|(key, (other, _))| {
                    other.mission_id == objective.mission_id && other.operation == Operation::Pickup
                        && !completed.contains(key)
                }) {
                    self.capacity_notice = Some("Effectue d’abord les retraits de ce contrat avant de valider ce dépôt.".into());
                    return;
                }
                completed.insert(action.key);
            }
            self.completed = completed;
            return;
        };
        let mut pending = BTreeMap::new();
        let mut transfers = Vec::new();
        for action in &actions {
            let Some((scu, total, operation)) = action.transfer else { return; };
            if self.completed.contains(&action.key) {
                return;
            }
            let (done, _) = pending.entry(action.key.clone()).or_insert_with(|| {
                (self.done_scu.get(&action.key).copied().unwrap_or(0), total)
            });
            let Some(next) = done.checked_add(scu).filter(|&value| value <= total) else { return; };
            *done = next;
            transfers.push((action.key.0.as_str(), operation, scu));
        }
        if !self.cargo_plan(capacity).can_perform(capacity, transfers) {
            self.capacity_notice = Some("Cet arrêt dépasse la capacité ou sa cargaison est encore à retirer.".into());
            return;
        }
        for (key, (done, total)) in pending {
            self.done_scu.insert(key.clone(), done);
            if done == total {
                self.completed.insert(key);
            }
        }
    }

    fn objective_line(&self, objective: &Objective) -> Line {
        self.objective_with_scu(objective, self.quantity(objective))
    }

    fn objective_with_scu(&self, objective: &Objective, scu: Option<u32>) -> Line {
        let contract = self.cargo_label(objective);
        let label = scu.map_or_else(|| contract.to_owned(), |scu| format!("{contract} · {scu} SCU"));
        let mission: String = objective.mission_id.chars().take(8).collect();
        Line::Objective(objective.operation, label, Some(mission))
    }
}

fn key(objective: &Objective) -> ObjectiveKey {
    (objective.mission_id.clone(), objective.objective_id.clone())
}

fn count_label(count: usize, noun: &str) -> String {
    let plural = if count == 1 { "" } else { "s" };
    format!("{count} {noun}{plural}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_event_removes_only_the_matching_contract_at_shared_stops() {
        let mut board = Board { capacity: NonZeroU32::new(120), ..Board::default() };
        let mut late = None;
        for mission in ["finished", "other"] {
            for (operation, id, place) in [(Operation::Pickup, "pickup_1", "Everus Harbor"), (Operation::Dropoff, "dropoff_1", "HUR-L4")] {
                let objective = Objective {
                    timestamp: String::new(), mission_id: mission.into(), objective_id: id.into(),
                    contract: "HaulCargo_AToB_RawOre_Quartz_Stanton1_SupplyGrade".into(),
                    contract_definition_id: String::new(), operation, zone_host_id: 1,
                    zone_session: 0, position: [1.0, 2.0, 3.0],
                };
                let location = Location::Named(place.into());
                if mission == "finished" {
                    late = Some(Event::LocationUpdated(objective.clone(), location.clone()));
                }
                board.observe(Event::QuantityUpdated(key(&objective), Some(10)));
                board.observe(Event::Objective(objective, location));
            }
        }
        assert!(board.observe(Event::ContractEnded("finished".into())));
        assert!(!board.observe(late.unwrap()));
        assert_eq!(board.missions().len(), 1);
        assert!(board.targets("finished").is_empty());
        assert_eq!(board.targets("other").len(), 2);
        for lines in [board.content(), board.route_content()] {
            assert_eq!(lines.iter().filter(|line| matches!(line, Line::Objective(_, _, Some(id)) if id == "other")).count(), 2);
            assert!(!lines.iter().any(|line| matches!(line, Line::Objective(_, _, Some(id)) if id == "finished")));
        }
    }

    #[test]
    fn mixed_dropoff_displays_only_the_resource_reported_for_that_objective() {
        let mut board = Board::default();
        let dropoff = Objective {
            timestamp: String::new(), mission_id: "mixed".into(), objective_id: "dropoff_1".into(),
            contract: "HaulCargo_SingleToMulti4_Processed_Mixed_PressIceProcFood_Stanton1_SmallGrade".into(),
            contract_definition_id: String::new(), operation: Operation::Dropoff, zone_host_id: 1,
            zone_session: 0, position: [1.0, 2.0, 3.0],
        };
        board.observe(Event::Objective(dropoff.clone(), Location::Named("HUR-L4".into())));
        assert_eq!(board.cargo_label(&dropoff), "Ressource à identifier");
        board.observe(Event::ResourceUpdated(key(&dropoff), Some("aliments transformés".into())));
        assert!(board.content().contains(&Line::Objective(Operation::Dropoff, "Aliments transformés".into(), Some("mixed".into()))));
    }

    #[test]
    fn capacity_keeps_unquantified_objectives_visible_in_the_route() {
        let mut board = Board { capacity: NonZeroU32::new(120), ..Board::default() };
        for (index, operation, place) in [(2, Operation::Pickup, "A"), (3, Operation::Pickup, "B"), (1, Operation::Dropoff, "C")] {
            board.observe(Event::Objective(Objective {
                timestamp: String::new(), mission_id: "mission".into(), objective_id: index.to_string(),
                contract: "HaulCargo_Multi4ToSingle_Waste_Waste_Stanton1_SmallGrade".into(),
                contract_definition_id: String::new(), operation, zone_host_id: 1,
                zone_session: 0, position: [1.0, 2.0, 3.0],
            }, Location::Named(place.into())));
        }
        let route = board.route_content();
        assert!(route.contains(&Line::Place("Objectifs à planifier".into())));
        let operations: Vec<_> = route.iter().filter_map(|line| match line {
            Line::Objective(operation, label, _) if label == "Déchets" => Some(*operation),
            _ => None,
        }).collect();
        assert_eq!(operations, [Operation::Pickup, Operation::Pickup, Operation::Dropoff]);
        assert!(route.iter().all(|line| !matches!(line, Line::Stop(..))));
    }

    #[test]
    fn refuses_to_validate_a_deposit_before_its_pickup_in_both_route_modes() {
        let mut board = Board::default();
        for (operation, id, place) in [(Operation::Pickup, "pickup_1", "Z"), (Operation::Dropoff, "dropoff_1", "A")] {
            let objective = Objective {
                timestamp: String::new(), mission_id: "mission".into(), objective_id: id.into(),
                contract: "HaulCargo_AToB_RawOre_Quartz_Stanton1_SupplyGrade".into(),
                contract_definition_id: String::new(), operation, zone_host_id: 1,
                zone_session: 0, position: [1.0, 2.0, 3.0],
            };
            board.observe(Event::Objective(objective, Location::Named(place.into())));
            board.observe(Event::QuantityUpdated(("mission".into(), id.into()), Some(10)));
        }
        for capacity in [None, NonZeroU32::new(120)] {
            board.capacity = capacity;
            board.completed.clear();
            board.done_scu.clear();
            let mut stops = board.route_content().into_iter().filter_map(|line| match line {
                Line::Stop(_, name, actions) => Some((name, actions)),
                _ => None,
            });
            let (origin, pickup) = stops.next().unwrap();
            let (destination, deposit) = stops.next().unwrap();
            assert_eq!((origin.as_str(), destination.as_str()), ("Z", "A"));
            board.complete_stop(deposit.clone());
            assert!(board.completed.is_empty());
            assert!(board.capacity_notice.is_some());
            board.complete_stop(pickup);
            board.complete_stop(deposit);
            assert_eq!(board.completed.len(), 2);
        }
    }

    #[test]
    fn groups_across_contracts_and_moves_updated_objectives() {
        let marker = |mission: &str, operation| Objective {
            timestamp: String::new(),
            mission_id: mission.into(),
            objective_id: "objective".into(),
            contract: "HaulCargo_Test".into(),
            contract_definition_id: String::new(),
            operation,
            zone_host_id: 1,
            zone_session: 0,
            position: [1.0, 2.0, 3.0],
        };
        let mut board = Board::default();
        let pickup = marker("mission1", Operation::Pickup);
        board.observe(Event::Objective(pickup.clone(), Location::Unknown));
        board.observe(Event::Objective(
            marker("mission2", Operation::Dropoff), Location::Named("HDPC-Test".into()),
        ));
        assert!(board.content().iter().any(|line| matches!(line, Line::Detail(text) if text.contains("Lieu inconnu"))));
        board.observe(Event::LocationUpdated(pickup, Location::Named("HDPC-Test".into())));
        assert_eq!(
            board.content(),
            [
                Line::Lead("Objectifs par lieu".into(), "1 retrait  ·  1 dépôt".into()),
                Line::Place("HDPC-Test".into()),
                Line::Objective(Operation::Pickup, "Test".into(), Some("mission1".into())),
                Line::Objective(Operation::Dropoff, "Test".into(), Some("mission2".into())),
                Line::Gap,
            ]
        );
        assert!(board.status_line().contains("2 contrats détectés"));
    }
}
