use crate::parser::Objective;

// Exact marker positions verified against HUD notifications, or the mobiGlas
// capture for Everus Harbor. The contract group narrows the coordinate match.
const STANTON1: &[(&str, [f64; 3])] = &[
    ("Everus Harbor", [-507742.3125, -903464.4375, 496489.0625]),
    ("HDPC-Cassillo", [-789715.940114, 615354.400685, -2353.089599]),
    ("HDPC-Farnesway", [129223.337423, 63887.560398, 989574.572256]),
    ("HUR-L2 Faithful Dream Station", [4132735.044805, -1967277.639212, -527794.260616]),
    ("Sakura Sun Magnolia Workcenter", [-229373.108770, -864792.873355, -446960.041887]),
    ("Spatioport Teasa", [-328668.004989, -756979.729284, 566539.556100]),
];

pub(crate) fn resolve(objective: &Objective) -> Option<&'static str> {
    if objective.contract.split('_').any(|part| part == "Stanton1") {
        return STANTON1.iter().find_map(|&(name, point)| (point == objective.position).then_some(name));
    }
    None
}
