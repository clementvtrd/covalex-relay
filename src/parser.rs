const MARKER: &str = "<CLocalMissionPhaseMarker::CreateMarker> Creating objective marker:";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Pickup,
    Dropoff,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Objective {
    pub timestamp: String,
    pub mission_id: String,
    pub objective_id: String,
    pub contract: String,
    pub contract_definition_id: String,
    pub operation: Operation,
    pub zone_host_id: u64,
    /// Scope of the zone identifier within the log stream.
    pub zone_session: usize,
    pub position: [f64; 3],
}

fn field<'a>(fields: &'a str, label: &str) -> Option<&'a str> {
    // A field begins at the start of the message or after a field separator.
    let value = fields.split(", ").find_map(|part| {
        part.trim_start().strip_prefix(label)?.trim_start().strip_prefix('[')
    })?;
    let (value, _) = value.split_once(']')?;
    (!value.is_empty()).then_some(value)
}

pub fn parse_objective(line: &str) -> Option<Objective> {
    let (prefix, fields) = line.split_once(MARKER)?;
    let (timestamp, _) = prefix.strip_prefix('<')?.split_once('>')?;
    let contract = field(fields, "contract")?;
    if field(fields, "generator name")? != "Covalex_Hauling"
        || !contract.starts_with("HaulCargo_")
    {
        return None;
    }

    let objective_id = field(fields, "objectiveId")?;
    let operation = match objective_id.split_once('_')? {
        ("pickup", suffix) if !suffix.is_empty() => Operation::Pickup,
        ("dropoff", suffix) if !suffix.is_empty() => Operation::Dropoff,
        _ => return None,
    };

    let (_, position) = fields.split_once(", position [")?;
    let (position, _) = position.split_once(']')?;
    let mut coordinates = position.split(',');
    let mut point = [0.0_f64; 3];
    for (coordinate, axis) in point.iter_mut().zip(["x:", "y:", "z:"]) {
        *coordinate = coordinates.next()?.trim_start().strip_prefix(axis)?.trim().parse().ok()?;
        if !coordinate.is_finite() {
            return None;
        }
    }
    if coordinates.next().is_some() {
        return None;
    }

    Some(Objective {
        timestamp: timestamp.to_owned(),
        mission_id: field(fields, "missionId")?.to_owned(),
        objective_id: objective_id.to_owned(),
        contract: contract.to_owned(),
        contract_definition_id: field(fields, "contractDefinitionId")?.to_owned(),
        operation,
        zone_host_id: field(fields, "zoneHostId")?.parse().ok()?,
        zone_session: 0,
        position: point,
    })
}
