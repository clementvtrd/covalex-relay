use crate::{
    parser::{Objective, Operation},
    places::Location,
    route::place_for,
};
use std::{cmp::Reverse, collections::BTreeMap, num::NonZeroU32};

const MAX_VISITS: usize = 2_000;

pub struct CargoInput<'a> {
    pub objective: &'a Objective,
    pub location: Location,
    pub quantity: Option<u32>,
    pub completed: bool,
    pub done_scu: u32,
}

pub struct CargoAction<'a> {
    pub objective: &'a Objective,
    pub scu: u32,
    pub total: u32,
}

pub struct CargoStop<'a> {
    pub name: String,
    pub actions: Vec<CargoAction<'a>>,
    pub load_after: u32,
}

#[derive(Default)]
pub struct CargoPlan<'a> {
    pub stops: Vec<CargoStop<'a>>,
    pub waiting_contracts: usize,
    pub waiting_missions: Vec<&'a str>,
    pub onboard: BTreeMap<&'a str, u32>,
    pub blocked: bool,
    pub limited: bool,
    pub optimal: bool,
}

impl CargoPlan<'_> {
    pub fn load(&self) -> u64 {
        self.onboard.values().map(|&load| u64::from(load)).sum()
    }

    pub fn can_perform<'a>(
        &self, capacity: NonZeroU32, actions: impl IntoIterator<Item = (&'a str, Operation, u32)>,
    ) -> bool {
        let mut onboard = self.onboard.clone();
        let mut load = self.load();
        if self.blocked || load > u64::from(capacity.get()) {
            return false;
        }
        for (mission, operation, scu) in actions {
            let cargo = onboard.entry(mission).or_default();
            match operation {
                Operation::Pickup => {
                    load += u64::from(scu);
                    if load > u64::from(capacity.get()) {
                        return false;
                    }
                    *cargo += scu;
                }
                Operation::Dropoff => {
                    if scu > *cargo {
                        return false;
                    }
                    *cargo -= scu;
                    load -= u64::from(scu);
                }
            }
        }
        true
    }
}

struct Job<'a> {
    objective: &'a Objective,
    mission: usize,
    total: u32,
}

struct Place {
    name: String,
    pickups: Vec<usize>,
    dropoffs: Vec<usize>,
}

#[derive(Clone, Default)]
struct State {
    remaining: Vec<u32>,
    onboard: Vec<u32>,
    load: u32,
}

fn side_total(items: &[CargoInput<'_>], operation: Operation) -> Option<u32> {
    let mut matching = items.iter().filter(|item| item.objective.operation == operation).peekable();
    matching.peek()?;
    matching.try_fold(0u32, |sum, item| sum.checked_add(item.quantity?))
}

fn quantities(items: &mut [CargoInput<'_>]) -> bool {
    let pickups = side_total(items, Operation::Pickup);
    let dropoffs = side_total(items, Operation::Dropoff);
    for (operation, total) in [(Operation::Pickup, dropoffs), (Operation::Dropoff, pickups)] {
        if let Some(total) = total {
            let mut missing = items.iter().enumerate()
                .filter(|(_, item)| item.objective.operation == operation && item.quantity.is_none());
            if let Some((index, _)) = missing.next() {
                if missing.next().is_none() {
                    let known = items.iter().filter(|item| item.objective.operation == operation)
                        .try_fold(0u32, |sum, item| sum.checked_add(item.quantity.unwrap_or(0)));
                    items[index].quantity = known.and_then(|sum| total.checked_sub(sum)).filter(|&value| value > 0);
                }
            }
        }
    }
    side_total(items, Operation::Pickup)
        .zip(side_total(items, Operation::Dropoff))
        .is_some_and(|(pickup, dropoff)| pickup != 0 && pickup == dropoff)
}

pub fn plan<'a>(items: impl IntoIterator<Item = CargoInput<'a>>, capacity: NonZeroU32) -> CargoPlan<'a> {
    let mut missions = BTreeMap::<&str, Vec<CargoInput<'a>>>::new();
    for item in items {
        missions.entry(&item.objective.mission_id).or_default().push(item);
    }
    let mut plan = CargoPlan::default();
    let mut places = BTreeMap::new();
    let mut jobs = Vec::new();
    let mut state = State::default();

    for (mission_id, mut items) in missions {
        if items.iter().all(|item| item.completed) {
            continue;
        }
        let mixed = items.iter().any(|item| item.objective.contract.contains("_Mixed_"));
        let unsupported = items.iter().any(|item| item.objective.contract.contains("_Interstellar_"));
        let mixed_fits_whole = !mixed || (
            items.iter().filter(|item| item.objective.operation == Operation::Pickup).count() == 1
            && side_total(&items, Operation::Dropoff).is_some_and(|total| total <= capacity.get())
        );
        if unsupported || !mixed_fits_whole || !quantities(&mut items) {
            plan.waiting_contracts += 1;
            plan.waiting_missions.push(mission_id);
            // A contract already touched may put an unquantified load in the hold.
            plan.blocked |= items.iter().any(|item| item.completed || item.done_scu != 0);
            continue;
        }
        let done = |item: &CargoInput| {
            if item.completed { item.quantity.unwrap() } else { item.done_scu }
        };
        let loaded: u64 = items.iter().filter(|item| item.objective.operation == Operation::Pickup)
            .map(|item| u64::from(done(item))).sum();
        let delivered: u64 = items.iter().filter(|item| item.objective.operation == Operation::Dropoff)
            .map(|item| u64::from(done(item))).sum();
        let onboard = loaded.checked_sub(delivered).and_then(|load| u32::try_from(load).ok());
        let Some(onboard) = onboard.filter(|_| items.iter().all(|item| done(item) <= item.quantity.unwrap())) else {
            plan.blocked = true;
            continue;
        };
        plan.onboard.insert(mission_id, onboard);
        let mission = state.onboard.len();
        state.onboard.push(onboard);
        for item in items {
            let total = item.quantity.unwrap();
            let remaining = total - done(&item);
            if remaining == 0 {
                continue;
            }
            let index = jobs.len();
            let (key, name, _) = place_for(item.objective, item.location, index);
            let place = places.entry(key).or_insert_with(|| Place {
                name, pickups: Vec::new(), dropoffs: Vec::new(),
            });
            match item.objective.operation {
                Operation::Pickup => place.pickups.push(index),
                Operation::Dropoff => place.dropoffs.push(index),
            }
            jobs.push(Job { objective: item.objective, mission, total });
            state.remaining.push(remaining);
        }
    }
    let load = plan.load();
    if plan.blocked || load > u64::from(capacity.get()) {
        plan.blocked = true;
        return plan;
    }
    state.load = load as u32;
    let places: Vec<_> = places.into_values().collect();
    let mut previous = None;
    for _ in 0..MAX_VISITS {
        if state.remaining.iter().all(|&scu| scu == 0) {
            break;
        }
        let choice = places.iter().enumerate().filter_map(|(index, place)| {
            let mut next = state.clone();
            let mut actions = Vec::new();
            let mut unloaded = u64::from(unload(&jobs, place, &mut next, &mut actions));
            let picked = load_cargo(&jobs, place, &mut next, &mut actions, capacity.get());
            unloaded += u64::from(unload(&jobs, place, &mut next, &mut actions));
            (!actions.is_empty()).then_some(((unloaded, picked, previous == Some(index), Reverse(index)), next, actions))
        }).max_by_key(|(score, _, _)| *score);
        let Some(((.., Reverse(index)), next, actions)) = choice else {
            plan.blocked = true;
            break;
        };
        let actions = actions.into_iter().map(|(index, scu)| {
            let job = &jobs[index];
            CargoAction { objective: job.objective, total: job.total, scu }
        });
        if previous == Some(index) {
            let stop = plan.stops.last_mut().unwrap();
            stop.actions.extend(actions);
            stop.load_after = next.load;
        } else {
            plan.stops.push(CargoStop {
                name: places[index].name.clone(), actions: actions.collect(), load_after: next.load,
            });
        }
        previous = Some(index);
        state = next;
    }
    plan.limited = state.remaining.iter().any(|&scu| scu != 0) && !plan.blocked;
    plan.optimal = !plan.limited && !plan.blocked && plan.stops.len() == places.len();
    plan
}

fn unload(jobs: &[Job<'_>], place: &Place, state: &mut State, actions: &mut Vec<(usize, u32)>) -> u32 {
    let mut total = 0;
    for &index in &place.dropoffs {
        let mission = jobs[index].mission;
        let scu = state.remaining[index].min(state.onboard[mission]);
        if scu > 0 {
            state.remaining[index] -= scu;
            state.onboard[mission] -= scu;
            state.load -= scu;
            actions.push((index, scu));
            total += scu;
        }
    }
    total
}

fn load_cargo(
    jobs: &[Job<'_>], place: &Place, state: &mut State, actions: &mut Vec<(usize, u32)>, capacity: u32,
) -> u32 {
    let mut total = 0;
    // Load consignments that fit whole before splitting those that require a rotation.
    for split in [false, true] {
        for &index in &place.pickups {
            let remaining = state.remaining[index];
            let free = capacity - state.load;
            if remaining == 0 || free == 0 || (!split && remaining > free)
                || (split && remaining <= capacity)
            {
                continue;
            }
            let scu = remaining.min(free);
            state.remaining[index] -= scu;
            state.onboard[jobs[index].mission] += scu;
            state.load += scu;
            actions.push((index, scu));
            total += scu;
        }
    }
    total
}
