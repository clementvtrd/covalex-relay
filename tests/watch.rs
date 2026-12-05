#![cfg(windows)]

use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

struct WatchProcess {
    child: Child,
    directory: PathBuf,
    output: Receiver<String>,
}

impl WatchProcess {
    fn start(scenario: &str, initial: Option<&str>) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sc-hauling-watch-{}-{scenario}",
            std::process::id()
        ));
        fs::create_dir(&directory).unwrap();
        let log = directory.join("Game.log");
        if let Some(initial) = initial {
            fs::write(&log, initial).unwrap();
        }
        let mut child = Command::new(env!("CARGO_BIN_EXE_covalex-relay"))
            .arg("watch")
            .arg(&log)
            .env("STAR_CITIZEN_HAULING_CORRECTIONS", directory.join("lieux-confirmes.tsv"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (sender, output) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, directory, output }
    }

    fn expect(&self, text: &str) {
        let line = self.output.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(line.contains(text), "Attendu {text:?}, reçu {line:?}");
    }
}

impl Drop for WatchProcess {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_file(self.directory.join("Game.log"));
        let _ = fs::remove_file(self.directory.join("Game.old"));
        let _ = fs::remove_file(self.directory.join("lieux-confirmes.tsv"));
        let _ = fs::remove_dir(&self.directory);
    }
}

fn marker(objective: &str) -> String {
    format!(
        "<2026-01-01T10:00:00.000Z> [Notice] <CLocalMissionPhaseMarker::CreateMarker> \
         Creating objective marker: missionId [test], generator name [Covalex_Hauling], \
         contract [HaulCargo_Example], contractDefinitionId[example-definition], \
         objectiveId [{objective}], zoneHostId [42], position [x: 1, y: 2, z: 3]"
    )
}

fn append(path: &Path, text: &str) {
    OpenOptions::new().append(true).open(path).unwrap().write_all(text.as_bytes()).unwrap();
}

#[test]
fn follows_complete_lines_and_recovers_after_replacement_and_truncation() {
    let watcher = WatchProcess::start("rotation", Some(&format!("{}\r\n", marker("pickup_old"))));
    let log = watcher.directory.join("Game.log");
    watcher.expect("fin du journal");

    let pickup = marker("pickup_new");
    append(&log, &pickup[..80]);
    assert_eq!(
        watcher.output.recv_timeout(Duration::from_millis(1200)),
        Err(mpsc::RecvTimeoutError::Timeout)
    );
    append(&log, &format!("{}\r\n{pickup}\r\n", &pickup[80..]));
    watcher.expect("HaulCargo_Example");
    watcher.expect("pickup_new");

    fs::rename(&log, watcher.directory.join("Game.old")).unwrap();
    watcher.expect("Journal inaccessible");
    fs::write(&log, format!("{pickup}\n{}\n", marker("dropoff_replaced"))).unwrap();
    watcher.expect("Journal disponible");
    watcher.expect("HaulCargo_Example");
    watcher.expect("dropoff_replaced");

    // Rewrite past the old offset to exercise detection even after the file grows back.
    let replacement = format!("{}\n{}\n", "x".repeat(900), marker("dropoff_reset"));
    fs::write(&log, replacement).unwrap();
    watcher.expect("Journal réinitialisé");
    watcher.expect("HaulCargo_Example");
    watcher.expect("dropoff_reset");
}

#[test]
fn reads_from_start_when_the_game_creates_the_log_later() {
    let watcher = WatchProcess::start("absent", None);
    watcher.expect("Journal inaccessible");
    fs::write(watcher.directory.join("Game.log"), format!("{}\n", marker("pickup_first"))).unwrap();
    watcher.expect("Journal disponible");
    watcher.expect("HaulCargo_Example");
    watcher.expect("pickup_first");
}

#[test]
fn updates_a_displayed_location_and_learns_from_existing_log() {
    let label = |objective: &str, name: &str| {
        format!(
            "<SHUDEvent_OnNotification> Added notification \"New Objective: Deliver 0/2 SCU of cargo to {name}: \" \
             [13] to queue. New queue size: 2, MissionId: [test], ObjectiveId: [{objective}]\n"
        )
    };
    let old_marker = marker("dropoff_old").replace("x: 1", "x: 10");
    let history = format!("{old_marker}\n{}", label("dropoff_old", "Historical Place"));
    let watcher = WatchProcess::start("places", Some(&history));
    let log = watcher.directory.join("Game.log");
    watcher.expect("fin du journal");
    let known_pickup = marker("pickup_known").replace("x: 1", "x: 10");
    append(&log, &format!("{known_pickup}\n{}\n", marker("dropoff_new")));
    watcher.expect("HaulCargo_Example");
    watcher.expect("Historical Place");
    watcher.expect("HaulCargo_Example");
    watcher.expect("lieu inconnu");
    append(&log, &label("dropoff_new", "New Place"));
    watcher.expect("Lieu mis à jour");
    watcher.expect("New Place");

    fs::write(
        watcher.directory.join("lieux-confirmes.tsv"),
        "test\tdropoff_new\tLieu confirmé\n",
    ).unwrap();
    watcher.expect("Lieu mis à jour");
    watcher.expect("Lieu confirmé");
}
