use crate::{parser::{Objective, Operation}, places::Location};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap};

const SEARCH_TRANSITIONS: usize = 50_000;

pub struct Stop<'a> {
    pub name: String,
    pub actions: Vec<&'a Objective>,
}

pub struct Itinerary<'a> {
    pub stops: Vec<Stop<'a>>,
    pub optimal: bool,
    pub incomplete_contracts: usize,
    pub unresolved_stops: usize,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum PlaceKey {
    Named(String),
    Coordinates(usize, u64, [u64; 3]),
    Ambiguous(usize),
}

pub(crate) fn place_for(objective: &Objective, location: Location, action: usize) -> (PlaceKey, String, bool) {
    let (key, label) = match location {
        Location::Named(name) => return (PlaceKey::Named(name.clone()), name, false),
        Location::Ambiguous(names) => (PlaceKey::Ambiguous(action), format!("Lieu ambigu ({})", names.join(" / "))),
        Location::Unknown => {
            let point = objective.position.map(|value| if value == 0.0 { 0 } else { value.to_bits() });
            (PlaceKey::Coordinates(objective.zone_session, objective.zone_host_id, point), "Lieu inconnu".to_owned())
        }
    };
    let [x, y, z] = objective.position;
    (key, format!("{label} · zone {} · [{x:.1}, {y:.1}, {z:.1}]", objective.zone_host_id), true)
}

struct Place {
    name: String,
    unresolved: bool,
    pickups: Vec<usize>,
    dropoffs: Vec<usize>,
}

struct Problem<'a> {
    objectives: Vec<&'a Objective>,
    places: Vec<Place>,
    required_pickups: Vec<Vec<usize>>,
    mission_by_action: Vec<usize>,
}

pub fn plan<'a>(items: impl IntoIterator<Item = (&'a Objective, Location)>) -> Itinerary<'a> {
    plan_remaining(items, |_| false)
}

pub fn plan_remaining<'a>(
    items: impl IntoIterator<Item = (&'a Objective, Location)>,
    completed: impl Fn(&Objective) -> bool,
) -> Itinerary<'a> {
    let mut missions = BTreeMap::<&str, Vec<_>>::new();
    for (objective, location) in items {
        missions.entry(&objective.mission_id).or_default().push((objective, location));
    }
    let mut problem = Problem {
        objectives: Vec::new(),
        places: Vec::new(),
        required_pickups: Vec::new(),
        mission_by_action: Vec::new(),
    };
    let mut places = BTreeMap::new();
    let mut incomplete_contracts = 0;
    for objectives in missions.into_values() {
        let pickups = objectives.iter().filter(|(objective, _)| objective.operation == Operation::Pickup).count();
        if pickups == 0 || pickups == objectives.len() {
            incomplete_contracts += 1;
            continue;
        }
        let mission = problem.required_pickups.len();
        let mut required = Vec::with_capacity(pickups);
        for (objective, location) in objectives {
            if completed(objective) {
                continue;
            }
            let action = problem.objectives.len();
            let (key, name, unresolved) = place_for(objective, location, action);
            let place = places.entry(key).or_insert_with(|| Place {
                name,
                unresolved,
                pickups: Vec::new(),
                dropoffs: Vec::new(),
            });
            match objective.operation {
                Operation::Pickup => {
                    place.pickups.push(action);
                    required.push(action);
                }
                Operation::Dropoff => place.dropoffs.push(action),
            }
            problem.objectives.push(objective);
            problem.mission_by_action.push(mission);
        }
        problem.required_pickups.push(required);
    }
    problem.places = places.into_values().collect();

    let (path, optimal) = problem.solve();
    let unresolved_stops = path.iter().filter(|&&place| problem.places[place].unresolved).count();
    let mut state = vec![false; problem.objectives.len()];
    let stops = path.into_iter().map(|place| {
        let actions = problem.visit(&mut state, place).into_iter()
            .map(|index| problem.objectives[index])
            .collect();
        Stop { name: problem.places[place].name.clone(), actions }
    }).collect();
    Itinerary { stops, optimal, incomplete_contracts, unresolved_stops }
}

impl Problem<'_> {
    fn visit(&self, done: &mut [bool], place: usize) -> Vec<usize> {
        let place = &self.places[place];
        let mut actions = Vec::new();
        for &pickup in &place.pickups {
            if !done[pickup] {
                done[pickup] = true;
                actions.push(pickup);
            }
        }
        for &dropoff in &place.dropoffs {
            let mission = self.mission_by_action[dropoff];
            if !done[dropoff] && self.required_pickups[mission].iter().all(|&pickup| done[pickup]) {
                done[dropoff] = true;
                actions.push(dropoff);
            }
        }
        actions
    }

    fn lower_bound(&self, done: &[bool]) -> usize {
        // Every place with outstanding work still requires at least one visit.
        self.places.iter().filter(|place| {
            place.pickups.iter().chain(&place.dropoffs).any(|&action| !done[action])
        }).count()
    }

    fn finishable_place(&self, done: &[bool]) -> Option<usize> {
        self.places.iter().position(|place| {
            let remaining = place.pickups.iter().chain(&place.dropoffs).any(|&action| !done[action]);
            remaining && place.dropoffs.iter().all(|&dropoff| {
                let mission = self.mission_by_action[dropoff];
                done[dropoff] || self.required_pickups[mission].iter().all(|pickup| {
                    done[*pickup] || place.pickups.contains(pickup)
                })
            })
        })
    }

    fn greedy(&self, initial: &[bool]) -> Vec<usize> {
        let mut state = initial.to_vec();
        let mut path = Vec::new();
        while state.iter().any(|complete| !complete) {
            if let Some(place) = self.finishable_place(&state) {
                self.visit(&mut state, place);
                path.push(place);
                continue;
            }
            let (place, next, _) = (0..self.places.len()).map(|place| {
                let mut next = state.clone();
                let actions = self.visit(&mut next, place).len();
                (place, next, actions)
            }).max_by_key(|(place, _, actions)| (*actions, Reverse(*place)))
                .expect("unfinished actions always have at least one legal stop");
            path.push(place);
            state = next;
        }
        path
    }

    fn solve(&self) -> (Vec<usize>, bool) {
        let initial = vec![false; self.objectives.len()];
        let best = self.greedy(&initial);
        let lower_bound = self.lower_bound(&initial);
        if lower_bound == best.len() {
            return (best, true);
        }

        struct Node {
            done: Vec<bool>,
            visits: usize,
            previous: Option<(usize, usize)>,
        }
        let mut frontier = BinaryHeap::from([Reverse((lower_bound, Reverse(0), 0))]);
        let mut seen = HashMap::from([(initial.clone(), 0)]);
        let mut nodes = vec![Node { done: initial, visits: 0, previous: None }];
        let mut transitions = 0;
        while let Some(Reverse((bound, _, index))) = frontier.pop() {
            if seen[&nodes[index].done] != index {
                continue;
            }
            let node = &nodes[index];
            if bound == node.visits {
                let mut path = Vec::with_capacity(node.visits);
                let mut current = index;
                while let Some((parent, place)) = nodes[current].previous {
                    path.push(place);
                    current = parent;
                }
                path.reverse();
                return (path, true);
            }
            let visits = node.visits + 1;
            // A visit that finishes a place can be moved to the front of any optimal
            // suffix. It replaces a later visit and can only unlock other actions.
            let candidates = self.finishable_place(&node.done)
                .map_or(0..self.places.len(), |place| place..place + 1);
            for place in candidates {
                if transitions == SEARCH_TRANSITIONS {
                    return (best, false);
                }
                transitions += 1;
                let mut next = nodes[index].done.clone();
                if self.visit(&mut next, place).is_empty() {
                    continue;
                }
                let bound = visits + self.lower_bound(&next);
                if bound >= best.len() || seen.get(&next).is_some_and(|&other| nodes[other].visits <= visits) {
                    continue;
                }
                let child = nodes.len();
                seen.insert(next.clone(), child);
                nodes.push(Node { done: next, visits, previous: Some((index, place)) });
                frontier.push(Reverse((bound, Reverse(visits), child)));
            }
        }
        // Every feasible path shorter than the greedy result has been ruled out.
        (best, true)
    }
}
