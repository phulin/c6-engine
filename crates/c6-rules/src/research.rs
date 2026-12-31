//! Stock research costs, eras and direct prerequisites. Preserve previously
//! assigned IDs. The simulator rolls Future costs and edges once per match.
//! Edges are resolved after all nodes have been indexed.
use crate::{CivicDef, Era, Ruleset, TechDef};
use c6_core::{BitMask128, CivicKind, TechKind};

struct Node {
    collection_index: u16,
    key: &'static str,
    name: &'static str,
    era: Era,
    cost: i32,
    requires: &'static [&'static str],
}

const fn node(
    key: &'static str,
    name: &'static str,
    era: Era,
    cost: i32,
    requires: &'static [&'static str],
) -> Node {
    Node {
        collection_index: 0,
        key,
        name,
        era,
        cost,
        requires,
    }
}

impl Node {
    const fn at(mut self, index: u16) -> Self {
        self.collection_index = index;
        self
    }
}

fn edges(nodes: &[Node], node: &Node) -> Vec<u8> {
    node.requires
        .iter()
        .map(|&key| {
            nodes
                .iter()
                .position(|n| n.key == key)
                .expect("valid prerequisite") as u8
        })
        .collect()
}

fn mask(order: &[u8]) -> BitMask128 {
    BitMask128(order.iter().fold(0, |bits, i| bits | (1u128 << i)))
}

#[rustfmt::skip]
const TECHS: &[Node] = &[
    node("pottery", "Pottery", Era::Ancient, 25, &[]).at(0),
    node("animal_husbandry", "Animal Husbandry", Era::Ancient, 25, &[]).at(1),
    node("mining", "Mining", Era::Ancient, 25, &[]).at(2),
    node("sailing", "Sailing", Era::Ancient, 50, &[]).at(3),
    node("astrology", "Astrology", Era::Ancient, 50, &[]).at(4),
    node("irrigation", "Irrigation", Era::Ancient, 50, &["pottery"]).at(5),
    node("writing", "Writing", Era::Ancient, 50, &["pottery"]).at(7),
    node("archery", "Archery", Era::Ancient, 50, &["animal_husbandry"]).at(6),
    node("masonry", "Masonry", Era::Ancient, 80, &["mining"]).at(8),
    node("bronze_working", "Bronze Working", Era::Ancient, 80, &["mining"]).at(9),
    node("wheel", "The Wheel", Era::Ancient, 80, &["mining"]).at(10),
    node("shipbuilding", "Shipbuilding", Era::Classical, 200, &["sailing"]).at(15),
    node("horseback_riding", "Horseback Riding", Era::Classical, 120, &["archery"]).at(13),
    node("iron_working", "Iron Working", Era::Classical, 120, &["bronze_working"]).at(14),
    node("currency", "Currency", Era::Classical, 120, &["writing"]).at(12),
    node("engineering", "Engineering", Era::Classical, 200, &["wheel"]).at(18),
    node("construction", "Construction", Era::Classical, 200, &["masonry", "horseback_riding"]).at(17),
    node("machinery", "Machinery", Era::Medieval, 300, &["iron_working", "engineering"]).at(21),
    node("stirrups", "Stirrups", Era::Medieval, 390, &["horseback_riding", "apprenticeship"]).at(23),
    node("apprenticeship", "Apprenticeship", Era::Medieval, 300, &["currency", "horseback_riding"]).at(20),
    node("cartography", "Cartography", Era::Renaissance, 600, &["buttress"]).at(26),
    node("gunpowder", "Gunpowder", Era::Renaissance, 600, &["apprenticeship", "stirrups", "military_engineering"]).at(29),
    node("rocketry", "Rocketry", Era::Atomic, 1480, &["radio", "chemistry"]).at(51),
    node("celestial_navigation", "Celestial Navigation", Era::Classical, 120, &["sailing", "astrology"]).at(11),
    node("mathematics", "Mathematics", Era::Classical, 200, &["currency"]).at(16),
    node("military_tactics", "Military Tactics", Era::Medieval, 300, &["mathematics"]).at(19),
    node("buttress", "Buttress", Era::Medieval, 300, &["shipbuilding", "mathematics"]).at(67),
    node("education", "Education", Era::Medieval, 390, &["mathematics", "apprenticeship"]).at(22),
    node("military_engineering", "Military Engineering", Era::Medieval, 390, &["construction"]).at(24),
    node("castles", "Castles", Era::Medieval, 390, &["construction"]).at(25),
    node("mass_production", "Mass Production", Era::Renaissance, 600, &["education", "buttress", "military_tactics"]).at(27),
    node("banking", "Banking", Era::Renaissance, 600, &["education", "stirrups"]).at(28),
    node("printing", "Printing", Era::Renaissance, 600, &["machinery"]).at(30),
    node("square_rigging", "Square Rigging", Era::Renaissance, 730, &["cartography"]).at(31),
    node("astronomy", "Astronomy", Era::Renaissance, 730, &["education"]).at(32),
    node("metal_casting", "Metal Casting", Era::Renaissance, 730, &["gunpowder"]).at(33),
    node("siege_tactics", "Siege Tactics", Era::Renaissance, 730, &["castles"]).at(34),
    node("industrialization", "Industrialization", Era::Industrial, 930, &["square_rigging", "mass_production"]).at(35),
    node("scientific_theory", "Scientific Theory", Era::Industrial, 930, &["astronomy", "banking"]).at(36),
    node("ballistics", "Ballistics", Era::Industrial, 930, &["metal_casting"]).at(37),
    node("military_science", "Military Science", Era::Industrial, 930, &["siege_tactics", "printing"]).at(38),
    node("steam_power", "Steam Power", Era::Industrial, 1070, &["industrialization"]).at(39),
    node("sanitation", "Sanitation", Era::Industrial, 1070, &["scientific_theory"]).at(40),
    node("economics", "Economics", Era::Industrial, 1070, &["scientific_theory", "metal_casting"]).at(41),
    node("rifling", "Rifling", Era::Industrial, 1070, &["ballistics", "military_science"]).at(42),
    node("flight", "Flight", Era::Modern, 1250, &["industrialization", "scientific_theory"]).at(43),
    node("replaceable_parts", "Replaceable Parts", Era::Modern, 1250, &["economics"]).at(44),
    node("steel", "Steel", Era::Modern, 1250, &["rifling"]).at(45),
    node("refining", "Refining", Era::Modern, 1250, &["rifling"]).at(68),
    node("electricity", "Electricity", Era::Modern, 1370, &["steam_power"]).at(46),
    node("radio", "Radio", Era::Modern, 1370, &["steam_power", "flight"]).at(47),
    node("chemistry", "Chemistry", Era::Modern, 1370, &["sanitation", "replaceable_parts"]).at(48),
    node("combustion", "Combustion", Era::Modern, 1370, &["steel", "refining"]).at(49),
    node("advanced_flight", "Advanced Flight", Era::Atomic, 1480, &["radio"]).at(50),
    node("advanced_ballistics", "Advanced Ballistics", Era::Atomic, 1480, &["replaceable_parts", "steel"]).at(52),
    node("combined_arms", "Combined Arms", Era::Atomic, 1480, &["steel", "combustion"]).at(53),
    node("plastics", "Plastics", Era::Atomic, 1480, &["combustion"]).at(54),
    node("computers", "Computers", Era::Atomic, 1660, &["electricity", "radio"]).at(55),
    node("nuclear_fission", "Nuclear Fission", Era::Atomic, 1660, &["advanced_ballistics", "combined_arms"]).at(56),
    node("synthetic_materials", "Synthetic Materials", Era::Atomic, 1660, &["plastics"]).at(57),
    node("telecommunications", "Telecommunications", Era::Information, 1850, &["computers"]).at(58),
    node("satellites", "Satellites", Era::Information, 1850, &["advanced_flight", "rocketry"]).at(59),
    node("guidance_systems", "Guidance Systems", Era::Information, 1850, &["rocketry", "advanced_ballistics"]).at(60),
    node("lasers", "Lasers", Era::Information, 1850, &["nuclear_fission"]).at(61),
    node("composites", "Composites", Era::Information, 1850, &["synthetic_materials"]).at(62),
    node("stealth_technology", "Stealth Technology", Era::Information, 1850, &["synthetic_materials"]).at(63),
    node("robotics", "Robotics", Era::Information, 2155, &["computers", "satellites", "guidance_systems", "lasers"]).at(64),
    node("nanotechnology", "Nanotechnology", Era::Information, 2155, &["composites"]).at(65),
    node("nuclear_fusion", "Nuclear Fusion", Era::Information, 2155, &["lasers"]).at(66),
    node("seasteads", "Seasteads", Era::Future, 2200, &[]).at(69),
    node("advanced_ai", "Advanced AI", Era::Future, 2200, &[]).at(70),
    node("advanced_power_cells", "Advanced Power Cells", Era::Future, 2200, &[]).at(71),
    node("cybernetics", "Cybernetics", Era::Future, 2200, &[]).at(72),
    node("smart_materials", "Smart Materials", Era::Future, 2200, &[]).at(73),
    node("predictive_systems", "Predictive Systems", Era::Future, 2200, &[]).at(74),
    node("offworld_mission", "Offworld Mission", Era::Future, 2500, &[]).at(75),
    node("future_tech", "Future Tech", Era::Future, 2600, &[]).at(76),
];

#[rustfmt::skip]
const CIVICS: &[Node] = &[
    node("code_of_laws", "Code of Laws", Era::Ancient, 20, &[]).at(0),
    node("craftsmanship", "Craftsmanship", Era::Ancient, 40, &["code_of_laws"]).at(1),
    node("foreign_trade", "Foreign Trade", Era::Ancient, 40, &["code_of_laws"]).at(2),
    node("military_tradition", "Military Tradition", Era::Ancient, 50, &["craftsmanship"]).at(3),
    node("state_workforce", "State Workforce", Era::Ancient, 70, &["craftsmanship"]).at(4),
    node("early_empire", "Early Empire", Era::Ancient, 70, &["foreign_trade"]).at(5),
    node("mysticism", "Mysticism", Era::Ancient, 50, &["foreign_trade"]).at(6),
    node("games_and_recreation", "Games and Recreation", Era::Classical, 110, &["state_workforce"]).at(7),
    node("political_philosophy", "Political Philosophy", Era::Classical, 110, &["state_workforce", "early_empire"]).at(8),
    node("drama_and_poetry", "Drama and Poetry", Era::Classical, 110, &["early_empire"]).at(9),
    node("military_training", "Military Training", Era::Classical, 120, &["military_tradition", "games_and_recreation"]).at(10),
    node("theology", "Theology", Era::Classical, 120, &["drama_and_poetry", "mysticism"]).at(13),
    node("defensive_tactics", "Defensive Tactics", Era::Classical, 175, &["games_and_recreation", "political_philosophy"]).at(11),
    node("recorded_history", "Recorded History", Era::Classical, 175, &["political_philosophy", "drama_and_poetry"]).at(12),
    node("naval_tradition", "Naval Tradition", Era::Medieval, 220, &["defensive_tactics"]).at(14),
    node("feudalism", "Feudalism", Era::Medieval, 300, &["defensive_tactics"]).at(15),
    node("civil_service", "Civil Service", Era::Medieval, 300, &["defensive_tactics", "recorded_history"]).at(16),
    node("mercenaries", "Mercenaries", Era::Medieval, 340, &["military_training", "feudalism"]).at(17),
    node("divine_right", "Divine Right", Era::Medieval, 340, &["civil_service", "theology"]).at(20),
    node("medieval_faires", "Medieval Faires", Era::Medieval, 420, &["feudalism"]).at(18),
    node("guilds", "Guilds", Era::Medieval, 420, &["feudalism", "civil_service"]).at(19),
    node("exploration", "Exploration", Era::Renaissance, 440, &["mercenaries", "medieval_faires"]).at(21),
    node("reformed_church", "Reformed Church", Era::Renaissance, 440, &["guilds", "divine_right"]).at(24),
    node("humanism", "Humanism", Era::Renaissance, 600, &["medieval_faires", "guilds"]).at(22),
    node("diplomatic_service", "Diplomatic Service", Era::Renaissance, 600, &["guilds"]).at(23),
    node("mercantilism", "Mercantilism", Era::Renaissance, 720, &["humanism"]).at(25),
    node("the_enlightenment", "The Enlightenment", Era::Renaissance, 720, &["humanism", "diplomatic_service"]).at(26),
    node("colonialism", "Colonialism", Era::Industrial, 800, &["mercantilism"]).at(27),
    node("opera_ballet", "Opera and Ballet", Era::Industrial, 800, &["the_enlightenment"]).at(30),
    node("civil_engineering", "Civil Engineering", Era::Industrial, 1010, &["mercantilism"]).at(28),
    node("nationalism", "Nationalism", Era::Industrial, 1010, &["the_enlightenment"]).at(29),
    node("natural_history", "Natural History", Era::Industrial, 1050, &["colonialism"]).at(31),
    node("scorched_earth", "Scorched Earth", Era::Industrial, 1210, &["nationalism"]).at(32),
    node("urbanization", "Urbanization", Era::Industrial, 1210, &["civil_engineering", "nationalism"]).at(33),
    node("conservation", "Conservation", Era::Modern, 1540, &["natural_history"]).at(34),
    node("mass_media", "Mass Media", Era::Modern, 1540, &["natural_history", "urbanization"]).at(37),
    node("mobilization", "Mobilization", Era::Modern, 1540, &["urbanization", "scorched_earth"]).at(38),
    node("capitalism", "Capitalism", Era::Modern, 1580, &["mass_media"]).at(35),
    node("ideology", "Ideology", Era::Modern, 1640, &["mass_media", "mobilization"]).at(39),
    node("suffrage", "Suffrage", Era::Modern, 1640, &["ideology"]).at(40),
    node("totalitarianism", "Totalitarianism", Era::Modern, 1640, &["ideology"]).at(41),
    node("class_struggle", "Class Struggle", Era::Modern, 1640, &["ideology"]).at(42),
    node("nuclear_program", "Nuclear Program", Era::Modern, 1715, &["ideology"]).at(36),
    node("cultural_heritage", "Cultural Heritage", Era::Atomic, 1955, &["conservation"]).at(45),
    node("cold_war", "Cold War", Era::Atomic, 2185, &["ideology"]).at(43),
    node("professional_sports", "Professional Sports", Era::Atomic, 2185, &["ideology"]).at(44),
    node("rapid_deployment", "Rapid Deployment", Era::Atomic, 2415, &["cold_war"]).at(46),
    node("space_race", "Space Race", Era::Atomic, 2415, &["cold_war"]).at(47),
    node("globalization", "Globalization", Era::Information, 2880, &["rapid_deployment", "space_race"]).at(48),
    node("social_media", "Social Media", Era::Information, 2880, &["space_race", "professional_sports"]).at(49),
    node("environmentalism", "Environmentalism", Era::Information, 2880, &["cultural_heritage", "rapid_deployment"]).at(51),
    node("corporate_libertarianism", "Corporate Libertarianism", Era::Information, 3000, &["globalization", "social_media"]).at(52),
    node("digital_democracy", "Digital Democracy", Era::Information, 3000, &["globalization", "social_media"]).at(53),
    node("synthetic_technocracy", "Synthetic Technocracy", Era::Information, 3000, &["globalization", "social_media"]).at(54),
    node("near_future_governance", "Near Future Governance", Era::Information, 3100, &["environmentalism", "globalization"]).at(55),
    node("global_warming_mitigation", "Global Warming Mitigation", Era::Future, 3200, &[]).at(56),
    node("smart_power_doctrine", "Smart Power Doctrine", Era::Future, 3200, &[]).at(57),
    node("information_warfare", "Information Warfare", Era::Future, 3200, &[]).at(58),
    node("exodus_imperative", "Exodus Imperative", Era::Future, 3200, &[]).at(59),
    node("cultural_hegemony", "Cultural Hegemony", Era::Future, 3200, &[]).at(60),
    node("future_civic", "Future Civic", Era::Future, 3500, &[]).at(50),
];

pub(crate) fn install(r: &mut Ruleset) {
    r.techs = TECHS
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let prerequisite_order = edges(TECHS, n);
            TechDef {
                random_costs: (n.era == Era::Future && n.cost == 2200).then_some([2200, 2300]),
                victory_points: u16::from(n.key == "seasteads"),
                grants_promotion: None,
                urban_defenses: if n.key == "steel" { 400 } else { 0 },
                has_boost: !matches!(
                    n.key,
                    "pottery" | "animal_husbandry" | "mining" | "future_tech"
                ),
                kind: TechKind::new(i as u16),
                collection_index: n.collection_index,
                critical: matches!(
                    n.key,
                    "rocketry"
                        | "nuclear_fission"
                        | "lasers"
                        | "stealth_technology"
                        | "nuclear_fusion"
                        | "seasteads"
                        | "advanced_ai"
                        | "advanced_power_cells"
                        | "cybernetics"
                        | "smart_materials"
                        | "predictive_systems"
                        | "offworld_mission"
                ),
                key: n.key.into(),
                name: n.name.into(),
                era: n.era,
                cost: n.cost,
                prereqs: mask(&prerequisite_order),
                prerequisite_order,
                barbarian_free: matches!(n.key, "sailing" | "bronze_working" | "shipbuilding"),
                allows_embark: n.key == "shipbuilding",
                allows_ocean: n.key == "cartography",
                repeatable: n.key == "future_tech",
            }
        })
        .collect();
    // Each technology adjusts the owner's embarked base by its own amount.
    for (key, amount) in [("square_rigging", 1), ("steam_power", 2), ("combustion", 1)] {
        let tech = r.techs.iter().find(|t| t.key == key).unwrap().kind;
        r.global_modifiers.push(crate::ModifierDef {
            target: crate::TargetKind::Player,
            channel: crate::Channel::EmbarkedMovement,
            predicate: crate::Predicate::HasTech(tech),
            op: crate::ModifierOp::Add(amount),
        });
    }
    r.global_modifiers.push(crate::ModifierDef {
        target: crate::TargetKind::City,
        channel: crate::Channel::ProjectProductionPercent,
        predicate: crate::Predicate::Always,
        op: crate::ModifierOp::PerTechCompletion(
            r.techs.iter().find(|t| t.repeatable).unwrap().kind,
            5,
        ),
    });
    r.civics = CIVICS
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let prerequisite_order = edges(CIVICS, n);
            CivicDef {
                collection_index: n.collection_index,
                random_costs: (n.era == Era::Future && n.cost == 3200).then_some([3200, 3300]),
                victory_points: u16::from(n.key == "global_warming_mitigation"),
                favor: if n.key == "future_civic" { 50 } else { 0 },
                has_boost: n.era != Era::Future && !matches!(n.key, "code_of_laws" | "ideology"),
                kind: CivicKind::new(i as u16),
                key: n.key.into(),
                name: n.name.into(),
                era: n.era,
                cost: n.cost,
                prereqs: mask(&prerequisite_order),
                prerequisite_order,
                barbarian_free: false,
                grants_spy: matches!(
                    n.key,
                    "diplomatic_service" | "nationalism" | "ideology" | "cold_war"
                ),
                enforces_borders: n.key == "early_empire",
                enables_embassies: n.key == "diplomatic_service",
                unlocks_flanking: n.key == "military_tradition",
                envoy_grant: match n.key {
                    "mysticism" | "military_training" | "theology" | "naval_tradition"
                    | "mercenaries" => 1,
                    "colonialism" | "opera_ballet" | "scorched_earth" | "natural_history" => 2,
                    "conservation"
                    | "cultural_heritage"
                    | "near_future_governance"
                    | "global_warming_mitigation" => 3,
                    _ => 0,
                },
                trade_routes: u8::from(n.key == "foreign_trade"),
                governor_titles: u8::from(matches!(
                    n.key,
                    "state_workforce"
                        | "early_empire"
                        | "defensive_tactics"
                        | "recorded_history"
                        | "medieval_faires"
                        | "guilds"
                        | "civil_engineering"
                        | "nationalism"
                        | "mass_media"
                        | "mobilization"
                        | "globalization"
                        | "social_media"
                        | "near_future_governance"
                        | "future_civic"
                )),
                repeatable: n.key == "future_civic",
                grants_random_agenda: n.key == "nationalism",
                unlocks_formation: match n.key {
                    "nationalism" => Some(crate::MilitaryFormation::Corps),
                    "mobilization" => Some(crate::MilitaryFormation::Army),
                    _ => None,
                },
            }
        })
        .collect();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn all_research_is_reachable() {
        for (nodes, count) in [(TECHS, 77), (CIVICS, 61)] {
            assert_eq!(nodes.len(), count);
            let mut known = BitMask128::EMPTY;
            for _ in 0..count {
                for (i, n) in nodes.iter().enumerate() {
                    assert!(n.cost > 0);
                    if n.era == Era::Future {
                        assert!(n.requires.is_empty())
                    } else {
                        assert!(n.era == Era::Ancient || !n.requires.is_empty())
                    }
                    assert!(!nodes[..i].iter().any(|a| a.key == n.key));
                    if known.is_superset(mask(&edges(nodes, n))) {
                        known.insert(i);
                    }
                }
                if known.count() as usize == count {
                    break;
                }
            }
            assert_eq!(known.count() as usize, count);
        }
    }
}
