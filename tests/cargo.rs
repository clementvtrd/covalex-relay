use star_citizen_hauling::{
    cargo::{plan, CargoInput},
    parser::{Objective, Operation::{self, Dropoff, Pickup}},
    places::Location,
    replay::read_log,
};
use std::{io::Cursor, num::NonZeroU32};

fn objective(mission: &str, id: &str, operation: Operation) -> Objective {
    Objective {
        timestamp: String::new(), mission_id: mission.into(), objective_id: id.into(),
        contract: "HaulCargo_AToB_RawOre_Quartz_Stanton1_SupplyGrade".into(),
        contract_definition_id: "definition".into(), operation, zone_host_id: 1,
        zone_session: 0, position: [1.0, 2.0, 3.0],
    }
}

fn at<'a>(objective: &'a Objective, place: &str, quantity: Option<u32>) -> CargoInput<'a> {
    CargoInput { objective, location: Location::Named(place.into()), quantity, completed: false, done_scu: 0 }
}

#[test]
fn splits_a_direct_contract_at_the_hold_limit() {
    let pickup = objective("quartz", "pickup_0", Pickup);
    let dropoff = objective("quartz", "dropoff_0", Dropoff);
    let capacity = NonZeroU32::new(96).unwrap();
    let route = plan([at(&pickup, "A", None), at(&dropoff, "B", Some(104))], capacity);
    assert_eq!(route.waiting_contracts, 0);
    let stops: Vec<_> = route.stops.iter().map(|stop| (stop.name.as_str(), stop.actions[0].scu, stop.load_after)).collect();
    assert_eq!(stops, [("A", 96, 96), ("B", 96, 0), ("A", 8, 8), ("B", 8, 0)]);
    assert!(!route.can_perform(capacity, [("quartz", Dropoff, 96)]));
}

#[test]
fn resumes_with_partial_pickups_and_deliveries() {
    let pickup = objective("quartz", "pickup_0", Pickup);
    let dropoff = objective("quartz", "dropoff_0", Dropoff);
    let mut origin = at(&pickup, "A", None);
    let mut destination = at(&dropoff, "B", Some(104));
    origin.done_scu = 96;
    destination.done_scu = 0;
    let route = plan([origin, destination], NonZeroU32::new(96).unwrap());
    assert_eq!(route.load(), 96);
    assert_eq!(route.stops[0].name, "B");
    assert_eq!(route.stops[0].actions[0].scu, 96);
    assert_eq!(route.stops[1].actions[0].scu, 8);
}

#[test]
fn holds_a_contract_with_multiple_unknown_pickups() {
    let a = objective("quartz", "pickup_0", Pickup);
    let b = objective("quartz", "pickup_1", Pickup);
    let c = objective("quartz", "dropoff_0", Dropoff);
    let route = plan([at(&a, "A", None), at(&b, "B", None), at(&c, "C", Some(30))], NonZeroU32::new(20).unwrap());
    assert_eq!(route.waiting_contracts, 1);
    assert!(route.stops.is_empty());
}

#[test]
fn plans_single_origin_mixed_cargo_as_one_pickup_when_the_hold_fits() {
    let mut origin = objective("mixed", "pickup_0", Pickup);
    origin.contract = "HaulCargo_SingleToMulti4_Processed_Mixed_PressIceProcFood_Stanton1_SmallGrade".into();
    let mut first = origin.clone();
    first.operation = Dropoff;
    first.objective_id = "dropoff_0".into();
    let mut second = first.clone();
    second.objective_id = "dropoff_1".into();
    let inputs = || [at(&origin, "A", None), at(&first, "B", Some(7)), at(&second, "C", Some(6))];
    let route = plan(inputs(), NonZeroU32::new(13).unwrap());
    assert_eq!(route.waiting_contracts, 0);
    assert_eq!(route.stops[0].actions[0].scu, 13);
    assert_eq!(route.stops[0].load_after, 13);
    assert_eq!(route.stops[2].load_after, 0);
    let too_small = plan(inputs(), NonZeroU32::new(12).unwrap());
    assert_eq!(too_small.waiting_missions, ["mixed"]);
    assert!(too_small.stops.is_empty());
}

#[test]
fn keeps_small_loads_together_when_the_next_rotation_has_room() {
    let quartz_a = objective("quartz", "pickup_0", Pickup);
    let quartz_b = objective("quartz", "dropoff_0", Dropoff);
    let iron_b = objective("iron", "pickup_0", Pickup);
    let iron_c = objective("iron", "dropoff_0", Dropoff);
    let silicon_b = objective("silicon", "pickup_0", Pickup);
    let silicon_d = objective("silicon", "dropoff_0", Dropoff);
    let route = plan([
        at(&quartz_a, "A", None), at(&quartz_b, "B", Some(104)),
        at(&iron_b, "B", None), at(&iron_c, "C", Some(91)),
        at(&silicon_b, "B", None), at(&silicon_d, "D", Some(7)),
    ], NonZeroU32::new(96).unwrap());
    assert_eq!(route.stops.len(), 6);
    let silicon: Vec<_> = route.stops.iter().flat_map(|stop| stop.actions.iter())
        .filter(|action| action.objective.mission_id == "silicon")
        .map(|action| action.scu).collect();
    assert_eq!(silicon, [7, 7]);
}

#[test]
fn reads_french_quantities_by_objective() {
    let log = concat!(
        "<t> [Notice] <CLocalMissionPhaseMarker::CreateMarker> Creating objective marker: missionId [m], generator name [Covalex_Hauling], ",
        "contract [HaulCargo_Test], contractDefinitionId[d], objectiveId [dropoff_0], zoneHostId [1], position [x: 1, y: 2, z: 3]\n",
        "<t> [Notice] <SHUDEvent_OnNotification> Added notification \"Nouvel objectif : Livrez 4/104 SCU de Quartz (Brut) à Station B: \" ",
        "[1] to queue, MissionId: [m], ObjectiveId: [dropoff_0]\n"
    );
    let replay = read_log(Cursor::new(log)).unwrap();
    assert_eq!(replay.quantity(&replay.missions[0][0]), Some(104));
    assert_eq!(replay.resource(&replay.missions[0][0]), Some("Quartz (Brut)"));
}
