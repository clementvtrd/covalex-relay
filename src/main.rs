use star_citizen_hauling::{
    parser::{Objective, Operation},
    places::Location,
    replay::read_log,
    route::plan,
};
use std::env;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, BufReader, Write};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "Usage : covalex-relay [gui [chemin-vers-Game.log]]\n        covalex-relay <replay|watch|route> <chemin-vers-Game.log>";

fn print_objective(
    output: &mut impl Write,
    objective: &Objective,
    location: &Location,
) -> io::Result<()> {
    let operation = match objective.operation {
        Operation::Pickup => "Retrait",
        Operation::Dropoff => "Dépôt",
    };
    let [x, y, z] = objective.position;
    let place = match location {
        Location::Unknown => "lieu inconnu".to_owned(),
        Location::Named(name) => name.clone(),
        Location::Ambiguous(names) => format!("lieu ambigu ({})", names.join(" / ")),
    };
    writeln!(
        output,
        "  {operation} — {place} — zone {} — [{x}, {y}, {z}] — {}",
        objective.zone_host_id, objective.objective_id
    )
}

fn print_replay(path: &Path) -> io::Result<()> {
    let replay = read_log(BufReader::new(File::open(path)?))?;
    let resources = resources::Resources::for_log(path);
    let stdout = io::stdout();
    let mut output = stdout.lock();
    writeln!(output, "{} contrat(s) détecté(s)", replay.missions.len())?;
    for mission in &replay.missions {
        let first = &mission[0];
        writeln!(output, "\n{} — {}", first.contract, first.mission_id)?;
        if let Some(name) = resources.name(&first.contract) {
            writeln!(output, "Ressource · {name}")?;
        }
        for objective in mission {
            print_objective(&mut output, objective, &replay.location(objective))?;
        }
    }
    if replay.oversized_lines > 0 {
        eprintln!("{} ligne(s) trop longue(s) ignorée(s)", replay.oversized_lines);
    }
    output.flush()
}

fn print_route(path: &Path) -> io::Result<()> {
    let replay = read_log(BufReader::new(File::open(path)?))?;
    let resources = resources::Resources::for_log(path);
    let stdout = io::stdout();
    let mut output = stdout.lock();
    if let Some(capacity) = capacity::load() {
        use star_citizen_hauling::cargo::{self, CargoInput};
        let route = cargo::plan(replay.missions.iter().flatten().map(|item| CargoInput {
            objective: item, location: replay.location(item), quantity: replay.quantity(item),
            completed: false, done_scu: 0,
        }), capacity);
        writeln!(output, "Soute · {capacity} SCU")?;
        if route.waiting_contracts != 0 {
            writeln!(output, "{} contrat(s) en attente de quantités confirmées", route.waiting_contracts)?;
        }
        if route.blocked {
            writeln!(output, "Le chargement dépasse la capacité ou son volume est incertain.")?;
        } else if route.limited {
            writeln!(output, "Parcours partiel · la limite de calcul a été atteinte.")?;
        }
        writeln!(output, "{} arrêt(s) planifié(s)", route.stops.len())?;
        for (index, stop) in route.stops.into_iter().enumerate() {
            writeln!(output, "\n{}. {} — soute après arrêt {}/{} SCU", index + 1, stop.name, stop.load_after, capacity)?;
            for action in stop.actions {
                let operation = match action.objective.operation {
                    Operation::Pickup => "Retrait",
                    Operation::Dropoff => "Dépôt",
                };
                let cargo = resources.objective_name(action.objective, replay.resource(action.objective))
                    .unwrap_or(&action.objective.contract);
                writeln!(output, "   {operation} · {} SCU · {cargo}", action.scu)?;
            }
        }
        return output.flush();
    }
    let route = plan(replay.missions.iter().flatten().map(|item| (item, replay.location(item))));
    if route.stops.is_empty() {
        writeln!(output, "Aucun contrat avec un retrait et un dépôt détectés.")?;
    } else {
        let quality = if route.unresolved_stops > 0 {
            "estimation avec lieux à identifier"
        } else if route.optimal {
            "minimum calculé"
        } else {
            "itinéraire proposé"
        };
        writeln!(output, "{} arrêt(s) · {quality}", route.stops.len())?;
    }
    if route.incomplete_contracts > 0 {
        writeln!(output, "{} contrat(s) en attente de retraits ou de dépôts.", route.incomplete_contracts)?;
    }
    for (index, stop) in route.stops.into_iter().enumerate() {
        writeln!(output, "\n{}. {}", index + 1, stop.name)?;
        for action in stop.actions {
            let operation = match action.operation {
                Operation::Pickup => "Retrait",
                Operation::Dropoff => "Dépôt",
            };
            let cargo = resources.name(&action.contract).unwrap_or(&action.contract);
            writeln!(output, "   {operation} · {cargo} [{}]", action.mission_id)?;
        }
    }
    output.flush()
}

#[cfg(windows)]
fn print_watch(path: &Path) -> io::Result<()> {
    use star_citizen_hauling::watch::{follow, Event};

    let mut output = io::stdout().lock();
    follow(path, |event| {
        match event {
            Event::Started => writeln!(output, "Surveillance active à la fin du journal."),
            Event::Reopened => writeln!(output, "Journal disponible, surveillance active."),
            Event::Reset => writeln!(output, "Journal réinitialisé, lecture reprise au début."),
            Event::Unavailable(error) => {
                writeln!(output, "Journal inaccessible, nouvelle tentative en cours ({error}).")
            }
            Event::OversizedLine => writeln!(output, "Ligne trop longue ignorée."),
            Event::QuantityUpdated(_, _) | Event::ResourceUpdated(_, _) | Event::ContractAccepted { .. }
                | Event::ContractEnded(_) | Event::History(_) => Ok(()),
            Event::Objective(objective, location) => {
                writeln!(
                    output,
                    "{} — {} — {}",
                    objective.timestamp, objective.contract, objective.mission_id
                )?;
                print_objective(&mut output, &objective, &location)
            }
            Event::LocationUpdated(objective, location) => {
                writeln!(output, "Lieu mis à jour — {}", objective.mission_id)?;
                print_objective(&mut output, &objective, &location)
            }
        }?;
        output.flush()
    })
}

#[cfg(not(windows))]
fn print_watch(_: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "Le suivi en direct nécessite Windows"))
}

fn main() -> ExitCode {
    let mut args = env::args_os().skip(1);
    match (args.next(), args.next(), args.next()) {
        #[cfg(windows)]
        (None, None, None) => run_picker(),
        #[cfg(windows)]
        (Some(command), None, None) if command == OsStr::new("gui") => run_picker(),
        (Some(flag), None, None) if flag == OsStr::new("--help") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        (Some(command), Some(path), None) => {
            let path = Path::new(&path);
            match command.to_str() {
                #[cfg(windows)]
                Some("gui") => run_command("gui", path, gui::run),
                Some("watch") => run_command("watch", path, print_watch),
                Some("replay") => run_command("replay", path, print_replay),
                Some("route") => run_command("route", path, print_route),
                _ => print_usage(),
            }
        }
        _ => print_usage(),
    }
}

#[cfg(windows)]
fn run_picker() -> ExitCode {
    match gui::run_with_picker() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Échec de l’ouverture de Covalex Relay · {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_command(command: &str, path: &Path, run: fn(&Path) -> io::Result<()>) -> ExitCode {
    match run(path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Échec de {command} pour {} : {error}", path.display());
            ExitCode::FAILURE
        }
    }
}
#[cfg(windows)]
mod gui;


fn print_usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}
mod resources;
mod capacity;
