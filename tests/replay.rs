use star_citizen_hauling::{parser::Operation, places::Location, replay::read_log};
use std::io::BufReader;

fn marker(mission: &str, objective: &str, x: i32) -> String {
    format!(
        "<2026-01-01T10:00:00.000Z> [Notice] <CLocalMissionPhaseMarker::CreateMarker> \
         Creating objective marker: missionId [{mission}], generator name [Covalex_Hauling], \
         contract [HaulCargo_Example], contractDefinitionId[example-definition], \
         objectiveId [{objective}], markerEntityId [1], zoneHostId [42], \
         position [x: {x}, y: -2.5, z: 3]"
    )
}

#[test]
fn groups_direct_and_multi_stop_contracts_across_fragmented_reads() {
    let mut lines = vec![
        marker("direct", "pickup_0", 10),
        marker("reverse", "dropoff_0", 10),
        marker("direct", "dropoff_0", 20),
        marker("reverse", "pickup_0", 20),
        marker("direct", "pickup_0", 999),
        marker("split", "pickup_0", 10),
        marker("merge", "dropoff_0", 10),
        "MissionStartCommsNotification".to_owned(),
        marker("foreign", "pickup_0", 0).replace("Covalex_Hauling", "Other"),
        marker("foreign", "visit_0", 0),
        marker("foreign", "dropoff_0", 0).replace("x: 0", "x: NaN"),
    ];
    for stop in 0..4 {
        lines.push(marker("split", &format!("dropoff_{stop}"), stop));
    }
    for stop in 0..3 {
        lines.push(marker("merge", &format!("pickup_{stop}"), stop));
    }
    let log = lines.join("\r\n");
    let replay = read_log(BufReader::with_capacity(7, log.as_bytes())).unwrap();
    let counts: Vec<_> = replay.missions.iter().map(|mission| {
        let pickups = mission.iter().filter(|o| o.operation == Operation::Pickup).count();
        (pickups, mission.len() - pickups)
    }).collect();
    assert_eq!(counts, [(1, 1), (1, 1), (1, 4), (3, 1)]);
    let direct = &replay.missions[0];
    let reverse = &replay.missions[1];
    assert_eq!(direct[0].position, [10.0, -2.5, 3.0]);
    assert_eq!(direct[0].position, reverse[0].position);
    assert_eq!(direct[1].position, reverse[1].position);
    assert_ne!(direct[0].operation, reverse[0].operation);
    assert_eq!(direct[0].contract_definition_id, "example-definition");
    assert_eq!(direct[0].zone_host_id, 42);
}

#[test]
fn skips_oversized_and_invalid_utf8_lines_then_resumes() {
    let mut log = vec![b'x'; 100_000];
    log.extend_from_slice(b"\n\xff\n");
    log.extend_from_slice(marker("valid", "pickup_0", 1).as_bytes());
    let replay = read_log(BufReader::new(log.as_slice())).unwrap();
    assert_eq!(replay.oversized_lines, 1);
    assert_eq!(replay.missions.len(), 1);
    assert_eq!(replay.missions[0][0].mission_id, "valid");
}

#[test]
fn associates_names_by_marker_id_and_reuses_only_unambiguous_session_coordinates() {
    let notification = |mission: &str, name: &str| {
        format!(
            "<SHUDEvent_OnNotification> Added notification \"Nouvel objectif : Livrez 0/2 SCU de cargo à {name}: \" \
             [13] to queue. New queue size: 2, MissionId: [{mission}], ObjectiveId: [dropoff_0]"
        )
    };
    let log = [
        notification("first", "HDPC-Exemple A"),
        marker("first", "dropoff_0", 10),
        marker("same-place", "pickup_0", 10),
        marker("other-zone", "pickup_0", 10).replace("zoneHostId [42]", "zoneHostId [43]"),
        marker("conflict", "pickup_0", 20),
        marker("second", "dropoff_0", 20),
        notification("second", "HDPC-Exemple A"),
        marker("third", "dropoff_0", 20),
        notification("third", "HDPC-Exemple B"),
        "[Notice] <Join PU> address[example]".to_owned(),
        marker("other-session", "pickup_0", 10),
    ].join("\r\n");
    let replay = read_log(BufReader::with_capacity(11, log.as_bytes())).unwrap();
    let locations: Vec<_> = replay.missions.iter().map(|mission| replay.location(&mission[0])).collect();
    assert_eq!(
        locations,
        [
            Location::Named("HDPC-Exemple A".into()),
            Location::Named("HDPC-Exemple A".into()),
            Location::Unknown,
            Location::Ambiguous(vec!["HDPC-Exemple A".into(), "HDPC-Exemple B".into()]),
            Location::Named("HDPC-Exemple A".into()),
            Location::Named("HDPC-Exemple B".into()),
            Location::Unknown,
        ]
    );
}

#[test]
fn recognizes_the_confirmed_everus_harbor_marker() {
    let everus = |mission: &str, family: &str, z: &str| {
        marker(mission, "pickup_0", 10)
            .replace("HaulCargo_Example", &format!("HaulCargo_AToB_Quartz_{family}_Example"))
            .replace("x: 10, y: -2.5, z: 3", &format!("x: -507742.3125, y: -903464.4375, z: {z}"))
    };
    let log = [
        everus("everus", "Stanton1", "496489.0625"),
        everus("other_family", "Stanton2", "496489.0625"),
        everus("other_point", "Stanton1", "496489.1"),
    ].join("\n");
    let replay = read_log(BufReader::new(log.as_bytes())).unwrap();
    let names: Vec<_> = replay.missions.iter().map(|mission| replay.location(&mission[0])).collect();
    assert_eq!(
        names,
        [Location::Named("Everus Harbor".into()), Location::Unknown, Location::Unknown],
    );
}
