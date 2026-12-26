//! Stock research costs, eras and direct prerequisites. Preserve previously
//! assigned IDs. The randomized Future era uses one fixed, reachable layout.
//! Edges are resolved after all nodes have been indexed.
use crate::{CivicDef, Era, Ruleset, TechDef};
use c6_core::{BitMask128, CivicKind, TechKind};

struct Node {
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
        key,
        name,
        era,
        cost,
        requires,
    }
}

fn edges(nodes: &[Node], node: &Node) -> BitMask128 {
    let mut mask = BitMask128::EMPTY;
    for &key in node.requires {
        mask.insert(
            nodes
                .iter()
                .position(|n| n.key == key)
                .expect("valid prerequisite"),
        );
    }
    mask
}

#[rustfmt::skip]
const TECHS: &[Node] = &[
    node("pottery", "Pottery", Era::Ancient, 25, &[]),
    node("animal_husbandry", "Animal Husbandry", Era::Ancient, 25, &[]),
    node("mining", "Mining", Era::Ancient, 25, &[]),
    node("sailing", "Sailing", Era::Ancient, 50, &[]),
    node("astrology", "Astrology", Era::Ancient, 50, &[]),
    node("irrigation", "Irrigation", Era::Ancient, 50, &["pottery"]),
    node("writing", "Writing", Era::Ancient, 50, &["pottery"]),
    node("archery", "Archery", Era::Ancient, 50, &["animal_husbandry"]),
    node("masonry", "Masonry", Era::Ancient, 80, &["mining"]),
    node("bronze_working", "Bronze Working", Era::Ancient, 80, &["mining"]),
    node("wheel", "The Wheel", Era::Ancient, 80, &["mining"]),
    node("shipbuilding", "Shipbuilding", Era::Classical, 200, &["sailing"]),
    node("horseback_riding", "Horseback Riding", Era::Classical, 120, &["archery"]),
    node("iron_working", "Iron Working", Era::Classical, 120, &["bronze_working"]),
    node("currency", "Currency", Era::Classical, 120, &["writing"]),
    node("engineering", "Engineering", Era::Classical, 200, &["wheel"]),
    node("construction", "Construction", Era::Classical, 200, &["masonry", "horseback_riding"]),
    node("machinery", "Machinery", Era::Medieval, 300, &["iron_working", "engineering"]),
    node("stirrups", "Stirrups", Era::Medieval, 390, &["horseback_riding", "apprenticeship"]),
    node("apprenticeship", "Apprenticeship", Era::Medieval, 300, &["currency", "horseback_riding"]),
    node("cartography", "Cartography", Era::Renaissance, 600, &["shipbuilding", "buttress"]),
    node("gunpowder", "Gunpowder", Era::Renaissance, 600, &["apprenticeship", "stirrups", "military_engineering"]),
    node("rocketry", "Rocketry", Era::Atomic, 1480, &["radio", "chemistry"]),
    node("celestial_navigation", "Celestial Navigation", Era::Classical, 120, &["sailing", "astrology"]),
    node("mathematics", "Mathematics", Era::Classical, 200, &["currency"]),
    node("military_tactics", "Military Tactics", Era::Medieval, 300, &["mathematics"]),
    node("buttress", "Buttress", Era::Medieval, 300, &["shipbuilding", "mathematics"]),
    node("education", "Education", Era::Medieval, 390, &["mathematics", "apprenticeship"]),
    node("military_engineering", "Military Engineering", Era::Medieval, 390, &["construction"]),
    node("castles", "Castles", Era::Medieval, 390, &["construction"]),
    node("mass_production", "Mass Production", Era::Renaissance, 600, &["education", "shipbuilding", "buttress", "military_tactics"]),
    node("banking", "Banking", Era::Renaissance, 600, &["education", "stirrups"]),
    node("printing", "Printing", Era::Renaissance, 600, &["machinery"]),
    node("square_rigging", "Square Rigging", Era::Renaissance, 730, &["cartography"]),
    node("astronomy", "Astronomy", Era::Renaissance, 730, &["education"]),
    node("metal_casting", "Metal Casting", Era::Renaissance, 730, &["gunpowder"]),
    node("siege_tactics", "Siege Tactics", Era::Renaissance, 730, &["castles"]),
    node("industrialization", "Industrialization", Era::Industrial, 930, &["square_rigging", "mass_production"]),
    node("scientific_theory", "Scientific Theory", Era::Industrial, 930, &["astronomy", "banking"]),
    node("ballistics", "Ballistics", Era::Industrial, 930, &["metal_casting"]),
    node("military_science", "Military Science", Era::Industrial, 930, &["siege_tactics", "printing"]),
    node("steam_power", "Steam Power", Era::Industrial, 1070, &["industrialization"]),
    node("sanitation", "Sanitation", Era::Industrial, 1070, &["scientific_theory"]),
    node("economics", "Economics", Era::Industrial, 1070, &["scientific_theory", "metal_casting"]),
    node("rifling", "Rifling", Era::Industrial, 1070, &["ballistics", "military_science"]),
    node("flight", "Flight", Era::Modern, 1250, &["industrialization", "scientific_theory"]),
    node("replaceable_parts", "Replaceable Parts", Era::Modern, 1250, &["economics"]),
    node("steel", "Steel", Era::Modern, 1250, &["rifling"]),
    node("refining", "Refining", Era::Modern, 1250, &["rifling"]),
    node("electricity", "Electricity", Era::Modern, 1370, &["steam_power"]),
    node("radio", "Radio", Era::Modern, 1370, &["steam_power", "flight"]),
    node("chemistry", "Chemistry", Era::Modern, 1370, &["sanitation", "replaceable_parts"]),
    node("combustion", "Combustion", Era::Modern, 1370, &["steel", "refining"]),
    node("advanced_flight", "Advanced Flight", Era::Atomic, 1480, &["radio"]),
    node("advanced_ballistics", "Advanced Ballistics", Era::Atomic, 1480, &["replaceable_parts", "steel"]),
    node("combined_arms", "Combined Arms", Era::Atomic, 1480, &["steel", "combustion"]),
    node("plastics", "Plastics", Era::Atomic, 1480, &["combustion"]),
    node("computers", "Computers", Era::Atomic, 1660, &["electricity", "radio"]),
    node("nuclear_fission", "Nuclear Fission", Era::Atomic, 1660, &["advanced_ballistics", "combined_arms"]),
    node("synthetic_materials", "Synthetic Materials", Era::Atomic, 1660, &["plastics"]),
    node("telecommunications", "Telecommunications", Era::Information, 1850, &["computers"]),
    node("satellites", "Satellites", Era::Information, 1850, &["advanced_flight", "rocketry"]),
    node("guidance_systems", "Guidance Systems", Era::Information, 1850, &["rocketry", "advanced_ballistics"]),
    node("lasers", "Lasers", Era::Information, 1850, &["nuclear_fission"]),
    node("composites", "Composites", Era::Information, 1850, &["synthetic_materials"]),
    node("stealth_technology", "Stealth Technology", Era::Information, 1850, &["synthetic_materials"]),
    node("robotics", "Robotics", Era::Information, 2155, &["computers", "satellites", "guidance_systems", "lasers"]),
    node("nanotechnology", "Nanotechnology", Era::Information, 2155, &["composites"]),
    node("nuclear_fusion", "Nuclear Fusion", Era::Information, 2155, &["lasers"]),
    node("seasteads", "Seasteads", Era::Future, 2200, &["satellites"]),
    node("advanced_ai", "Advanced AI", Era::Future, 2200, &["robotics"]),
    node("advanced_power_cells", "Advanced Power Cells", Era::Future, 2200, &["nuclear_fusion"]),
    node("cybernetics", "Cybernetics", Era::Future, 2200, &["advanced_ai"]),
    node("smart_materials", "Smart Materials", Era::Future, 2200, &["nanotechnology", "advanced_power_cells"]),
    node("predictive_systems", "Predictive Systems", Era::Future, 2200, &["advanced_ai"]),
    node("offworld_mission", "Offworld Mission", Era::Future, 2500, &["smart_materials", "predictive_systems"]),
    node("future_tech", "Future Tech", Era::Future, 2600, &["offworld_mission", "seasteads", "cybernetics"]),
];

#[rustfmt::skip]
const CIVICS: &[Node] = &[
    node("code_of_laws", "Code of Laws", Era::Ancient, 20, &[]),
    node("craftsmanship", "Craftsmanship", Era::Ancient, 40, &["code_of_laws"]),
    node("foreign_trade", "Foreign Trade", Era::Ancient, 40, &["code_of_laws"]),
    node("military_tradition", "Military Tradition", Era::Ancient, 50, &["craftsmanship"]),
    node("state_workforce", "State Workforce", Era::Ancient, 70, &["craftsmanship"]),
    node("early_empire", "Early Empire", Era::Ancient, 70, &["foreign_trade"]),
    node("mysticism", "Mysticism", Era::Ancient, 50, &["foreign_trade"]),
    node("games_and_recreation", "Games and Recreation", Era::Classical, 110, &["state_workforce"]),
    node("political_philosophy", "Political Philosophy", Era::Classical, 110, &["state_workforce", "early_empire"]),
    node("drama_and_poetry", "Drama and Poetry", Era::Classical, 110, &["early_empire"]),
    node("military_training", "Military Training", Era::Classical, 120, &["military_tradition", "games_and_recreation"]),
    node("theology", "Theology", Era::Classical, 120, &["drama_and_poetry", "mysticism"]),
    node("defensive_tactics", "Defensive Tactics", Era::Classical, 175, &["games_and_recreation", "political_philosophy"]),
    node("recorded_history", "Recorded History", Era::Classical, 175, &["political_philosophy", "drama_and_poetry"]),
    node("naval_tradition", "Naval Tradition", Era::Medieval, 220, &["defensive_tactics"]),
    node("feudalism", "Feudalism", Era::Medieval, 300, &["defensive_tactics"]),
    node("civil_service", "Civil Service", Era::Medieval, 300, &["defensive_tactics", "recorded_history"]),
    node("mercenaries", "Mercenaries", Era::Medieval, 340, &["military_training", "feudalism"]),
    node("divine_right", "Divine Right", Era::Medieval, 340, &["civil_service", "theology"]),
    node("medieval_faires", "Medieval Faires", Era::Medieval, 420, &["feudalism"]),
    node("guilds", "Guilds", Era::Medieval, 420, &["feudalism", "civil_service"]),
    node("exploration", "Exploration", Era::Renaissance, 440, &["mercenaries", "medieval_faires"]),
    node("reformed_church", "Reformed Church", Era::Renaissance, 440, &["guilds", "divine_right"]),
    node("humanism", "Humanism", Era::Renaissance, 600, &["medieval_faires", "guilds"]),
    node("diplomatic_service", "Diplomatic Service", Era::Renaissance, 600, &["guilds"]),
    node("mercantilism", "Mercantilism", Era::Renaissance, 720, &["humanism"]),
    node("the_enlightenment", "The Enlightenment", Era::Renaissance, 720, &["humanism", "diplomatic_service"]),
    node("colonialism", "Colonialism", Era::Industrial, 800, &["mercantilism"]),
    node("opera_ballet", "Opera and Ballet", Era::Industrial, 800, &["the_enlightenment"]),
    node("civil_engineering", "Civil Engineering", Era::Industrial, 1010, &["mercantilism"]),
    node("nationalism", "Nationalism", Era::Industrial, 1010, &["the_enlightenment"]),
    node("natural_history", "Natural History", Era::Industrial, 1050, &["colonialism"]),
    node("scorched_earth", "Scorched Earth", Era::Industrial, 1210, &["nationalism"]),
    node("urbanization", "Urbanization", Era::Industrial, 1210, &["civil_engineering", "nationalism"]),
    node("conservation", "Conservation", Era::Modern, 1540, &["natural_history"]),
    node("mass_media", "Mass Media", Era::Modern, 1540, &["natural_history", "urbanization"]),
    node("mobilization", "Mobilization", Era::Modern, 1540, &["urbanization", "scorched_earth"]),
    node("capitalism", "Capitalism", Era::Modern, 1580, &["mass_media"]),
    node("ideology", "Ideology", Era::Modern, 1640, &["mass_media", "mobilization"]),
    node("suffrage", "Suffrage", Era::Modern, 1640, &["ideology"]),
    node("totalitarianism", "Totalitarianism", Era::Modern, 1640, &["ideology"]),
    node("class_struggle", "Class Struggle", Era::Modern, 1640, &["ideology"]),
    node("nuclear_program", "Nuclear Program", Era::Modern, 1715, &["ideology"]),
    node("cultural_heritage", "Cultural Heritage", Era::Atomic, 1955, &["conservation"]),
    node("cold_war", "Cold War", Era::Atomic, 2185, &["ideology"]),
    node("professional_sports", "Professional Sports", Era::Atomic, 2185, &["ideology"]),
    node("rapid_deployment", "Rapid Deployment", Era::Atomic, 2415, &["cold_war"]),
    node("space_race", "Space Race", Era::Atomic, 2415, &["cold_war"]),
    node("globalization", "Globalization", Era::Information, 2880, &["rapid_deployment", "space_race"]),
    node("social_media", "Social Media", Era::Information, 2880, &["space_race", "professional_sports"]),
    node("environmentalism", "Environmentalism", Era::Information, 2880, &["cultural_heritage", "rapid_deployment"]),
    node("corporate_libertarianism", "Corporate Libertarianism", Era::Information, 3000, &["globalization", "social_media"]),
    node("digital_democracy", "Digital Democracy", Era::Information, 3000, &["globalization", "social_media"]),
    node("synthetic_technocracy", "Synthetic Technocracy", Era::Information, 3000, &["globalization", "social_media"]),
    node("near_future_governance", "Near Future Governance", Era::Information, 3100, &["environmentalism", "globalization"]),
    node("global_warming_mitigation", "Global Warming Mitigation", Era::Future, 3200, &["near_future_governance"]),
    node("smart_power_doctrine", "Smart Power Doctrine", Era::Future, 3200, &["near_future_governance"]),
    node("information_warfare", "Information Warfare", Era::Future, 3200, &["smart_power_doctrine"]),
    node("exodus_imperative", "Exodus Imperative", Era::Future, 3200, &["near_future_governance"]),
    node("cultural_hegemony", "Cultural Hegemony", Era::Future, 3200, &["smart_power_doctrine"]),
    node("future_civic", "Future Civic", Era::Future, 3500, &["cultural_hegemony", "information_warfare", "global_warming_mitigation", "exodus_imperative"]),
];

pub(crate) fn install(r: &mut Ruleset) {
    r.techs = TECHS
        .iter()
        .enumerate()
        .map(|(i, n)| TechDef {
            kind: TechKind::new(i as u16),
            key: n.key.into(),
            name: n.name.into(),
            era: n.era,
            cost: n.cost,
            prereqs: edges(TECHS, n),
            barbarian_free: matches!(n.key, "sailing" | "bronze_working" | "shipbuilding"),
            allows_embark: n.key == "shipbuilding",
            boosts_embarked_movement: matches!(
                n.key,
                "square_rigging" | "steam_power" | "combustion"
            ),
            allows_ocean: n.key == "cartography",
            repeatable: n.key == "future_tech",
        })
        .collect();
    r.civics = CIVICS
        .iter()
        .enumerate()
        .map(|(i, n)| CivicDef {
            kind: CivicKind::new(i as u16),
            key: n.key.into(),
            name: n.name.into(),
            era: n.era,
            cost: n.cost,
            prereqs: edges(CIVICS, n),
            barbarian_free: false,
            grants_spy: matches!(
                n.key,
                "diplomatic_service" | "nationalism" | "ideology" | "cold_war"
            ),
            unlocks_flanking: n.key == "military_tradition",
            envoy_grant: match n.key {
                "mysticism" | "military_tradition" | "theology" | "naval_tradition"
                | "mercenaries" => 1,
                "colonialism" | "natural_history" | "conservation" | "capitalism"
                | "nuclear_program" => 2,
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
            )),
            repeatable: n.key == "future_civic",
            unlocks_formation: match n.key {
                "nationalism" => Some(crate::MilitaryFormation::Corps),
                "mobilization" => Some(crate::MilitaryFormation::Army),
                _ => None,
            },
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
                    assert!(n.era == Era::Ancient || !n.requires.is_empty());
                    assert!(!nodes[..i].iter().any(|a| a.key == n.key));
                    if known.is_superset(edges(nodes, n)) {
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
