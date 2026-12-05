use star_citizen_hauling::{
    parser::{Objective, Operation::{self, Dropoff, Pickup}},
    places::Location,
    route::plan,
};

fn action(mission: &str, operation: Operation, place: &str) -> (Objective, Location) {
    let objective = Objective {
        timestamp: String::new(),
        mission_id: mission.into(),
        objective_id: format!("{operation:?}_{place}"),
        contract: "HaulCargo_Test".into(),
        contract_definition_id: String::new(),
        operation,
        zone_host_id: 1,
        zone_session: 0,
        position: [1.0, 2.0, 3.0],
    };
    (objective, Location::Named(place.into()))
}

#[test]
fn finds_a_shorter_route_than_visiting_the_busiest_pickup_first() {
    let items = [
        action("first", Pickup, "A"), action("first", Dropoff, "C"),
        action("second", Pickup, "A"), action("second", Dropoff, "D"),
        action("third", Pickup, "B"), action("third", Dropoff, "A"),
    ];
    let route = plan(items.iter().map(|(objective, place)| (objective, place.clone())));
    assert!(route.optimal);
    assert_eq!(route.stops.len(), 4);
    assert_eq!(route.stops[0].name, "B");
    assert_eq!(route.stops[1].name, "A");
    assert_eq!(route.stops[1].actions.len(), 3);
}

#[test]
fn crossed_contracts_require_a_return_visit() {
    let items = [
        action("out", Pickup, "A"), action("out", Dropoff, "B"),
        action("back", Pickup, "B"), action("back", Dropoff, "A"),
    ];
    let route = plan(items.iter().map(|(objective, place)| (objective, place.clone())));
    assert!(route.optimal);
    assert_eq!(route.stops.len(), 3);
    assert_eq!(route.stops[0].name, route.stops[2].name);
    assert_eq!(route.stops[1].actions.len(), 2);
}

#[test]
fn finds_the_one_return_that_resolves_two_overlapping_cycles() {
    let items = [
        action("ab1", Pickup, "A"), action("ab1", Dropoff, "B"),
        action("ab2", Pickup, "A"), action("ab2", Dropoff, "B"),
        action("ab3", Pickup, "A"), action("ab3", Dropoff, "B"),
        action("ba", Pickup, "B"), action("ba", Dropoff, "A"),
        action("bc", Pickup, "B"), action("bc", Dropoff, "C"),
        action("cb", Pickup, "C"), action("cb", Dropoff, "B"),
    ];
    let route = plan(items.iter().map(|(objective, place)| (objective, place.clone())));
    assert!(route.optimal);
    assert_eq!(route.stops.len(), 4);
    assert_eq!(route.stops.first().unwrap().name, "B");
    assert_eq!(route.stops.last().unwrap().name, "B");
}

#[test]
fn waits_for_every_pickup_and_handles_pickup_and_dropoff_at_the_same_place() {
    let items = [
        action("multi", Dropoff, "A"), action("multi", Pickup, "B"),
        action("multi", Pickup, "A"), action("multi", Dropoff, "C"),
    ];
    let route = plan(items.iter().map(|(objective, place)| (objective, place.clone())));
    assert!(route.optimal);
    assert_eq!(route.stops.iter().map(|stop| stop.name.as_str()).collect::<Vec<_>>(), ["B", "A", "C"]);
    assert_eq!(route.stops[1].actions.iter().map(|item| item.operation).collect::<Vec<_>>(), [Pickup, Dropoff]);
}

#[test]
fn holds_incomplete_contracts_and_keeps_unresolved_stops_separate() {
    let mut items = [
        action("full", Pickup, "A"), action("full", Dropoff, "B"),
        action("full", Dropoff, "C"), action("incomplete", Dropoff, "A"),
    ];
    items[1].1 = Location::Unknown;
    items[2].1 = Location::Ambiguous(vec!["B".into(), "C".into()]);
    let route = plan(items.iter().map(|(objective, place)| (objective, place.clone())));
    assert_eq!(route.incomplete_contracts, 1);
    assert_eq!(route.unresolved_stops, 2);
    assert_eq!(route.stops.len(), 3);
    assert!(route.stops[1..].iter().all(|stop| stop.name.starts_with("Lieu")));
}

#[test]
fn groups_unknown_coordinates_only_within_the_same_zone_and_session() {
    let mut items = [
        action("one", Pickup, "A"), action("one", Dropoff, "D"),
        action("two", Pickup, "A"), action("two", Dropoff, "D"),
        action("other-session", Pickup, "A"), action("other-session", Dropoff, "D"),
        action("other-zone", Pickup, "A"), action("other-zone", Dropoff, "D"),
    ];
    items[4].0.zone_session = 1;
    items[6].0.zone_host_id = 2;
    for (index, (_, place)) in items.iter_mut().enumerate() {
        if index % 2 == 0 {
            *place = Location::Unknown;
        }
    }
    let route = plan(items.iter().map(|(objective, place)| (objective, place.clone())));
    assert_eq!(route.unresolved_stops, 3);
    assert_eq!(route.stops.len(), 4);
    assert_eq!(route.stops.last().unwrap().actions.len(), 4);
}
