//! Stock unit data, including the base game and both expansions.
//! Rows are in stable ID order. Resolve forward upgrade references once at compile time.
use crate::{Domain, Era, FormationClass, Ruleset, UnitClass, UnitDef, UnitFlags};
use c6_core::UnitKind;

enum Unlock {
    Start,
    Tech(&'static str),
    Civic(&'static str),
}

#[rustfmt::skip]
pub(crate) fn install(r: &mut Ruleset) {
    use Unlock::*;
    let mut upgrades: Vec<&str> = Vec::new();
    let tech = |key: &str| r.techs.iter().find(|t| t.key == key).expect("unit tech");
    // Identity and unlock, economics and movement, combat stats, charges,
    // training costs and resource upkeep, obsolescence, upgrade, capabilities.
    macro_rules! unit {
        ($key:literal, $name:literal, $domain:ident, $formation:ident, $class:ident, $unlock:expr,
         $cost:literal, $moves:literal, $sight:literal, $maintenance:literal,
         $melee:literal, $ranged:literal, $bombard:literal, $range:literal, $aa:literal,
         $slots:literal, $religion:literal, $charges:literal, $progression:literal, $pop:literal,
         $res:literal, $need:literal, $upkeep:literal, $obsolete:literal, $upgrade:literal,
         [$($flag:ident),*]) => {{
            let flags = UnitFlags {
                concealed: matches!(UnitClass::$class,UnitClass::NavalRaider),
                detects_concealed: matches!(UnitClass::$class, UnitClass::NavalRaider) || matches!($key, "scout" | "destroyer"),
                $($flag: true,)* ..UnitFlags::default()
            };
            let (era, prereq_tech, prereq_civic) = match $unlock {
                Start => (Era::Ancient, None, None),
                Tech(k) => (tech(k).era, Some(tech(k).kind), None),
                Civic(k) => {
                    let c = r.civics.iter().find(|c| c.key == k).expect("unit civic");
                    (c.era, None, Some(c.kind))
                }
            };
            r.units.push(UnitDef {
                recruit_tags: crate::barbarians::RecruitTags::stock($key),
                early_embark: match $key {
                    "builder" => Some(tech("sailing").kind),
                    "trader" => Some(tech("celestial_navigation").kind),
                    _ => None,
                },
                creates_work: match $key {
                    "great_writer" => Some(crate::WorkKind::Writing),
                    "great_artist" => Some(crate::WorkKind::Art),
                    "great_musician" => Some(crate::WorkKind::Music),
                    _ => None,
                },
                promotion_class: match $key {
                    "apostle" => UnitClass::Apostle,
                    "spy" => UnitClass::Spy,
                    "warrior_monk" => UnitClass::Monk,
                    "rock_band" => UnitClass::RockBand,
                    "giant_death_robot" => UnitClass::GiantDeathRobot,
                    _ => UnitClass::$class,
                },
                kind: UnitKind::new(r.units.len() as u16), key: $key.into(), name: $name.into(),
                era, domain: Domain::$domain, formation: FormationClass::$formation, class: UnitClass::$class,
                cost: $cost, base_movement: $moves, sight: $sight, maintenance: $maintenance,
                melee: $melee, ranged: $ranged, bombard: $bombard, range: $range, anti_air: $aa,
                air_slots: $slots, religious_strength: $religion,
                religion_evict_percent: match $key {"missionary"=>10,"apostle"=>25,"inquisitor"=>75,_=>0},
                faith_building:match $key {"missionary"=>Some("shrine"),"apostle"|"inquisitor"=>Some("temple"),_=>None}.map(|key|r.buildings.iter().find(|b|b.key==key).expect("faith prerequisite").kind),
                charges: match $key { "great_writer" | "great_musician" => 2, "great_artist" => 3, _ => $charges },
                cost_progression: $progression, population_cost: $pop,
                faith_cost: if flags.faith_purchase { 2*$cost } else { 0 },
                prereq_tech, prereq_civic,
                prereq_resource: (!$res.is_empty()).then(|| r.resources.iter()
                    .find(|res| res.key == $res).expect("unit resource").kind),
                resource_cost: $need, resource_upkeep: $upkeep,
                obsolete_tech: (!$obsolete.is_empty()).then(|| tech($obsolete).kind),
                upgrade_to: None, flags, modifiers: Vec::new(),
            });
            upgrades.push($upgrade);
        }};
    }
    unit!("settler", "Settler", Land, Civilian, Civilian, Start, 80, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 30, 1, "", 0, 0, "", "", [can_found_city, capturable_civilian]);
    unit!("builder", "Builder", Land, Civilian, Civilian, Start, 50, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 3, 4, 0, "", 0, 0, "", "", [can_improve, capturable_civilian]);
    unit!("scout", "Scout", Land, LandCombat, Recon, Start, 30, 3, 2, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "skirmisher", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("warrior", "Warrior", Land, LandCombat, Melee, Start, 40, 2, 2, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "gunpowder", "swordsman", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("slinger", "Slinger", Land, LandCombat, Ranged, Start, 35, 2, 2, 0, 5, 15, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "machinery", "archer", [can_attack_after_moving]);
    unit!("archer", "Archer", Land, LandCombat, Ranged, Tech("archery"), 60, 2, 2, 1, 15, 25, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving]);
    unit!("spearman", "Spearman", Land, LandCombat, AntiCavalry, Tech("bronze_working"), 65, 2, 2, 1, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "metal_casting", "pikeman", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("heavy_chariot", "Heavy Chariot", Land, LandCombat, HeavyCavalry, Tech("wheel"), 65, 2, 2, 1, 28, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combustion", "knight", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("horseman", "Horseman", Land, LandCombat, LightCavalry, Tech("horseback_riding"), 80, 4, 2, 2, 36, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 20, 0, "synthetic_materials", "courser", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("swordsman", "Swordsman", Land, LandCombat, Melee, Tech("iron_working"), 90, 2, 2, 2, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("catapult", "Catapult", Land, LandCombat, Siege, Tech("engineering"), 120, 2, 2, 2, 25, 0, 35, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "steel", "trebuchet", []);
    unit!("knight", "Knight", Land, LandCombat, HeavyCavalry, Tech("stirrups"), 220, 4, 2, 4, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "composites", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("crossbowman", "Crossbowman", Land, LandCombat, Ranged, Tech("machinery"), 180, 2, 2, 3, 30, 40, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "field_cannon", [can_attack_after_moving]);
    unit!("musketman", "Musketman", Land, LandCombat, Melee, Tech("gunpowder"), 240, 2, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "advanced_ballistics", "line_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("infantry", "Infantry", Land, LandCombat, Melee, Tech("replaceable_parts"), 430, 2, 2, 6, 75, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "mechanized_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("galley", "Galley", Sea, Naval, NavalMelee, Tech("sailing"), 65, 3, 2, 1, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "steam_power", "caravel", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("caravel", "Caravel", Sea, Naval, NavalMelee, Tech("cartography"), 240, 4, 3, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combined_arms", "ironclad", [exerts_zoc, can_capture_cities, can_attack_after_moving, can_enter_ocean]);
    unit!("trader", "Trader", Land, Civilian, Civilian, Civic("foreign_trade"), 40, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, is_trader, ignores_closed_borders]);
    unit!("missionary", "Missionary", Land, Civilian, Religious, Start, 75, 4, 2, 0, 0, 0, 0, 0, 0, 0, 100, 3, 6, 0, "", 0, 0, "", "", [ignores_closed_borders, can_spread_religion, untrainable, faith_purchase]);
    unit!("apostle", "Apostle", Land, Civilian, Religious, Start, 200, 4, 2, 0, 0, 0, 0, 0, 0, 0, 110, 3, 15, 0, "", 0, 0, "", "", [launch_inquisition, theological_attack, ignores_closed_borders, can_spread_religion, untrainable, faith_purchase]);
    unit!("great_prophet", "Great Prophet", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, can_found_religion, untrainable]);
    unit!("great_general", "Great General", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, general_aura, untrainable]);
    unit!("inquisitor", "Inquisitor", Land, Civilian, Religious, Start, 75, 4, 2, 0, 0, 0, 0, 0, 0, 0, 75, 3, 6, 0, "", 0, 0, "", "", [requires_inquisition, theological_attack, ignores_closed_borders, untrainable, faith_purchase]);
    unit!("guru", "Guru", Land, Civilian, Religious, Start, 120, 4, 2, 0, 0, 0, 0, 0, 0, 0, 90, 0, 12, 0, "", 0, 0, "", "", [ignores_closed_borders, untrainable, faith_purchase]);
    unit!("warrior_monk", "Warrior Monk", Land, LandCombat, Melee, Start, 100, 3, 2, 2, 40, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, untrainable, faith_purchase]);
    unit!("archaeologist", "Archaeologist", Land, Civilian, Civilian, Civic("natural_history"), 400, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!("great_admiral", "Great Admiral", Sea, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, can_enter_ocean, untrainable]);
    unit!("great_engineer", "Great Engineer", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!("great_merchant", "Great Merchant", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!("great_scientist", "Great Scientist", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!("great_writer", "Great Writer", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!("great_artist", "Great Artist", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!("great_musician", "Great Musician", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!("spy", "Spy", Land, Civilian, Civilian, Civic("diplomatic_service"), 225, 1, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0, 75, 0, "", 0, 0, "", "", [ignores_closed_borders, spy]);
    unit!("naturalist", "Naturalist", Land, Civilian, Civilian, Civic("conservation"), 300, 4, 3, 0, 0, 0, 0, 0, 0, 0, 0, 1, 50, 0, "", 0, 0, "", "", [untrainable, faith_purchase, can_create_park]);
    unit!("barbarian_horseman", "Barbarian Horseman", Land, LandCombat, LightCavalry, Start, 40, 3, 2, 1, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("barbarian_horse_archer", "Barbarian Horse Archer", Land, LandCombat, Ranged, Start, 35, 3, 2, 1, 10, 15, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving, unique]);
    unit!("sumerian_war_cart", "Sumerian War Cart", Land, LandCombat, HeavyCavalry, Start, 55, 3, 2, 0, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "stirrups", "knight", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("norwegian_longship", "Norwegian Longship", Sea, Naval, NavalMelee, Tech("sailing"), 65, 3, 2, 1, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "electricity", "caravel", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("battering_ram", "Battering Ram", Land, Support, Support, Tech("masonry"), 65, 2, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "siege_tower", [ram]);
    unit!("greek_hoplite", "Greek Hoplite", Land, LandCombat, AntiCavalry, Tech("bronze_working"), 65, 2, 2, 1, 28, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "metal_casting", "pikeman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("scythian_horse_archer", "Scythian Horse Archer", Land, LandCombat, Ranged, Tech("horseback_riding"), 100, 4, 2, 2, 20, 25, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving, unique]);
    unit!("roman_legion", "Roman Legion", Land, LandCombat, Melee, Tech("iron_working"), 110, 2, 2, 2, 40, 0, 0, 0, 0, 0, 0, 1, 0, 0, "iron", 10, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("kongo_shield_bearer", "Kongo Shield Bearer", Land, LandCombat, Melee, Tech("iron_working"), 110, 2, 2, 2, 38, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 5, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("siege_tower", "Siege Tower", Land, Support, Support, Tech("machinery"), 100, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "medic", [siege_tower]);
    unit!("quadrireme", "Quadrireme", Sea, Naval, NavalRanged, Tech("shipbuilding"), 120, 3, 2, 2, 20, 25, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "steel", "frigate", [exerts_zoc, can_attack_after_moving]);
    unit!("egyptian_chariot_archer", "Egyptian Chariot Archer", Land, LandCombat, Ranged, Tech("wheel"), 90, 2, 2, 1, 25, 35, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving, unique]);
    unit!("japanese_samurai", "Japanese Samurai", Land, LandCombat, Melee, Civic("feudalism"), 160, 2, 2, 3, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("norwegian_berserker", "Norwegian Berserker", Land, LandCombat, Melee, Tech("military_tactics"), 160, 2, 2, 3, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("indian_varu", "Indian Varu", Land, LandCombat, HeavyCavalry, Tech("horseback_riding"), 120, 2, 3, 2, 40, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combustion", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("arabian_mamluk", "Arabian Mamluk", Land, LandCombat, HeavyCavalry, Tech("stirrups"), 220, 4, 2, 4, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "composites", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("chinese_crouching_tiger", "Chinese Crouching Tiger", Land, LandCombat, Ranged, Tech("machinery"), 140, 2, 2, 3, 30, 50, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "field_cannon", [can_attack_after_moving, unique]);
    unit!("military_engineer", "Military Engineer", Land, Support, Support, Tech("military_engineering"), 170, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, "", 0, 0, "", "", [capturable_civilian, engineer]);
    unit!("pikeman", "Pikeman", Land, LandCombat, AntiCavalry, Tech("military_tactics"), 180, 2, 2, 2, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "composites", "pike_and_shot", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("spanish_conquistador", "Spanish Conquistador", Land, LandCombat, Melee, Tech("gunpowder"), 250, 2, 2, 4, 58, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "advanced_ballistics", "line_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("bombard", "Bombard", Land, LandCombat, Siege, Tech("metal_casting"), 280, 2, 2, 4, 45, 0, 55, 2, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "guidance_systems", "artillery", []);
    unit!("frigate", "Frigate", Sea, Naval, NavalRanged, Tech("square_rigging"), 280, 4, 2, 5, 45, 55, 0, 2, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "lasers", "battleship", [exerts_zoc, can_attack_after_moving, can_enter_ocean]);
    unit!("privateer", "Privateer", Sea, Naval, NavalRaider, Civic("mercantilism"), 280, 4, 2, 4, 40, 50, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "lasers", "submarine", [exerts_zoc, can_attack_after_moving, can_enter_ocean]);
    unit!("english_seadog", "English Seadog", Sea, Naval, NavalRaider, Civic("mercantilism"), 280, 4, 2, 4, 40, 55, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "telecommunications", "submarine", [exerts_zoc, can_attack_after_moving, can_enter_ocean, unique]);
    unit!("field_cannon", "Field Cannon", Land, LandCombat, Ranged, Tech("ballistics"), 330, 2, 2, 5, 50, 60, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "telecommunications", "machine_gun", [can_attack_after_moving]);
    unit!("cavalry", "Cavalry", Land, LandCombat, LightCavalry, Tech("military_science"), 330, 5, 2, 5, 62, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 20, 0, "", "helicopter", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("russian_cossack", "Russian Cossack", Land, LandCombat, LightCavalry, Tech("military_science"), 340, 5, 2, 5, 67, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "", "helicopter", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("english_redcoat", "English Redcoat", Land, LandCombat, Melee, Tech("military_science"), 360, 2, 2, 5, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "", "infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("french_garde_imperiale", "French Garde Imperiale", Land, LandCombat, Melee, Tech("military_science"), 360, 2, 2, 5, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "", "infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("medic", "Medic", Land, Support, Support, Tech("sanitation"), 370, 2, 2, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "supply_convoy", []);
    unit!("ironclad", "Ironclad", Sea, Naval, NavalMelee, Tech("steam_power"), 380, 5, 3, 5, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0, "coal", 1, 1, "", "destroyer", [exerts_zoc, can_capture_cities, can_attack_after_moving, can_enter_ocean]);
    unit!("american_rough_rider", "American Rough Rider", Land, LandCombat, HeavyCavalry, Tech("ballistics"), 385, 5, 2, 2, 67, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combustion", "tank", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("ranger", "Ranger", Land, LandCombat, Recon, Tech("rifling"), 380, 3, 2, 5, 45, 60, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "spec_ops", [can_attack_after_moving]);
    unit!("observation_balloon", "Observation Balloon", Land, Support, Support, Tech("flight"), 240, 2, 3, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "drone", []);
    unit!("biplane", "Biplane", Air, Air, AirFighter, Tech("flight"), 430, 6, 4, 6, 80, 75, 0, 4, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "fighter", [can_attack_after_moving]);
    unit!("artillery", "Artillery", Land, LandCombat, Siege, Tech("steel"), 430, 2, 2, 6, 60, 0, 80, 2, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "rocket_artillery", []);
    unit!("battleship", "Battleship", Sea, Naval, NavalRanged, Tech("refining"), 430, 5, 2, 6, 60, 70, 0, 3, 90, 0, 0, 0, 0, 0, "coal", 1, 1, "", "missile_cruiser", [exerts_zoc, can_attack_after_moving, can_enter_ocean]);
    unit!("brazilian_minas_geraes", "Brazilian Minas Geraes", Sea, Naval, NavalRanged, Civic("nationalism"), 430, 5, 2, 6, 70, 80, 0, 3, 95, 0, 0, 0, 0, 0, "coal", 1, 1, "", "missile_cruiser", [exerts_zoc, can_attack_after_moving, can_enter_ocean, unique]);
    unit!("submarine", "Submarine", Sea, Naval, NavalRaider, Tech("electricity"), 480, 3, 2, 6, 65, 75, 0, 2, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "nuclear_submarine", [can_attack_after_moving, can_enter_ocean]);
    unit!("german_uboat", "German Uboat", Sea, Naval, NavalRaider, Tech("electricity"), 430, 3, 3, 6, 65, 75, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "nuclear_submarine", [can_attack_after_moving, can_enter_ocean, unique]);
    unit!("at_crew", "AT Crew", Land, LandCombat, AntiCavalry, Tech("chemistry"), 400, 2, 2, 4, 75, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "modern_at", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("tank", "Tank", Land, LandCombat, HeavyCavalry, Tech("combustion"), 480, 4, 2, 6, 85, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "modern_armor", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("fighter", "Fighter", Air, Air, AirFighter, Tech("advanced_flight"), 520, 8, 4, 7, 100, 100, 0, 5, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "jet_fighter", [can_attack_after_moving]);
    unit!("american_p51", "American P51", Air, Air, AirFighter, Tech("advanced_flight"), 520, 10, 4, 7, 105, 105, 0, 5, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "jet_fighter", [can_attack_after_moving, unique]);
    unit!("bomber", "Bomber", Air, Air, AirBomber, Tech("advanced_flight"), 560, 10, 4, 7, 85, 0, 110, 10, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "jet_bomber", [can_attack_after_moving, wmd_capable]);
    unit!("antiair_gun", "Antiair Gun", Land, Support, Support, Tech("advanced_ballistics"), 455, 2, 2, 2, 0, 0, 0, 1, 90, 0, 0, 0, 0, 0, "", 0, 0, "", "mobile_sam", []);
    unit!("machine_gun", "Machine Gun", Land, LandCombat, Ranged, Tech("advanced_ballistics"), 540, 2, 2, 6, 70, 85, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving]);
    unit!("aircraft_carrier", "Aircraft Carrier", Sea, Naval, NavalCarrier, Tech("combined_arms"), 540, 3, 2, 7, 65, 0, 0, 0, 0, 2, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, can_enter_ocean]);
    unit!("destroyer", "Destroyer", Sea, Naval, NavalMelee, Tech("combined_arms"), 540, 4, 3, 7, 85, 0, 0, 0, 90, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, can_enter_ocean]);
    unit!("helicopter", "Helicopter", Land, LandCombat, LightCavalry, Tech("synthetic_materials"), 600, 4, 3, 7, 86, 0, 0, 0, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("nuclear_submarine", "Nuclear Submarine", Sea, Naval, NavalRaider, Tech("telecommunications"), 680, 4, 2, 8, 80, 85, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving, can_enter_ocean, wmd_capable]);
    unit!("mechanized_infantry", "Mechanized Infantry", Land, LandCombat, Melee, Tech("satellites"), 650, 3, 2, 8, 85, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("rocket_artillery", "Rocket Artillery", Land, LandCombat, Siege, Tech("guidance_systems"), 680, 3, 3, 8, 70, 0, 100, 3, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", []);
    unit!("mobile_sam", "Mobile SAM", Land, Support, Support, Tech("guidance_systems"), 590, 3, 2, 4, 0, 0, 0, 1, 100, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!("jet_fighter", "Jet Fighter", Air, Air, AirFighter, Tech("lasers"), 650, 10, 5, 8, 110, 110, 0, 6, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "", [can_attack_after_moving]);
    unit!("jet_bomber", "Jet Bomber", Air, Air, AirBomber, Tech("stealth_technology"), 700, 15, 5, 8, 90, 0, 120, 15, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "", [can_attack_after_moving, wmd_capable]);
    unit!("missile_cruiser", "Missile Cruiser", Sea, Naval, NavalRanged, Tech("lasers"), 680, 5, 3, 8, 75, 90, 0, 3, 110, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_attack_after_moving, can_enter_ocean]);
    unit!("modern_at", "Modern AT", Land, LandCombat, AntiCavalry, Tech("composites"), 580, 3, 2, 8, 85, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("modern_armor", "Modern Armor", Land, LandCombat, HeavyCavalry, Tech("composites"), 680, 4, 2, 8, 95, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("man_at_arms", "Man-at-Arms", Land, LandCombat, Melee, Tech("apprenticeship"), 160, 2, 2, 3, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("line_infantry", "Line Infantry", Land, LandCombat, Melee, Tech("military_science"), 360, 2, 2, 5, 65, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "satellites", "infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("trebuchet", "Trebuchet", Land, LandCombat, Siege, Tech("military_engineering"), 200, 2, 2, 3, 35, 0, 45, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "steel", "bombard", []);
    unit!("spec_ops", "Spec Ops", Land, LandCombat, Recon, Tech("plastics"), 520, 3, 2, 7, 60, 65, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving]);
    unit!("drone", "Drone", Land, Support, Support, Tech("computers"), 420, 3, 5, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!("pike_and_shot", "Pike and Shot", Land, LandCombat, AntiCavalry, Tech("metal_casting"), 250, 2, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combined_arms", "at_crew", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!("supply_convoy", "Supply Convoy", Land, Support, Support, Tech("combustion"), 450, 4, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!("zulu_impi", "Zulu Impi", Land, LandCombat, AntiCavalry, Tech("military_tactics"), 125, 2, 2, 1, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "composites", "pike_and_shot", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("korean_hwacha", "Korean Hwacha", Land, LandCombat, Ranged, Tech("gunpowder"), 250, 2, 2, 3, 45, 60, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "machine_gun", [can_attack_after_moving, unique]);
    unit!("scottish_highlander", "Scottish Highlander", Land, LandCombat, Recon, Tech("rifling"), 380, 3, 2, 5, 50, 65, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "spec_ops", [exerts_zoc, can_attack_after_moving, unique]);
    unit!("de_zeven_provincien", "De Zeven Provincien", Sea, Naval, NavalRanged, Tech("square_rigging"), 280, 4, 2, 5, 50, 60, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "lasers", "battleship", [exerts_zoc, can_attack_after_moving, can_enter_ocean, unique]);
    unit!("mongolian_keshig", "Mongolian Keshig", Land, LandCombat, Ranged, Tech("stirrups"), 160, 4, 2, 3, 35, 45, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "field_cannon", [can_attack_after_moving, unique]);
    unit!("georgian_khevsureti", "Georgian Khevsureti", Land, LandCombat, Melee, Tech("military_tactics"), 160, 2, 2, 3, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("mapuche_malon_raider", "Mapuche Malon Raider", Land, LandCombat, LightCavalry, Tech("gunpowder"), 230, 4, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "cavalry", [advanced_pillaging, exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("cree_okihtcitaw", "Cree Okihtcitaw", Land, LandCombat, Recon, Start, 40, 3, 2, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "ranger", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("skirmisher", "Skirmisher", Land, LandCombat, Recon, Tech("machinery"), 150, 3, 2, 2, 20, 30, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "ranger", [can_attack_after_moving]);
    unit!("courser", "Courser", Land, LandCombat, LightCavalry, Tech("castles"), 200, 5, 2, 3, 46, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 20, 0, "synthetic_materials", "cavalry", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("cuirassier", "Cuirassier", Land, LandCombat, HeavyCavalry, Tech("ballistics"), 330, 4, 2, 5, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "combustion", "tank", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!("giant_death_robot", "Giant Death Robot", Land, LandCombat, Melee, Tech("robotics"), 1500, 5, 3, 15, 130, 120, 0, 3, 90, 0, 0, 0, 0, 0, "uranium", 1, 3, "", "", [fights_embarked, exerts_zoc, can_attack_after_moving]);
    unit!("rock_band", "Rock Band", Land, Civilian, Civilian, Civic("cold_war"), 300, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50, 0, "", 0, 0, "", "", [ignores_closed_borders, untrainable, faith_purchase]);
    unit!("canada_mountie", "Canada Mountie", Land, LandCombat, LightCavalry, Civic("conservation"), 290, 5, 4, 3, 62, 0, 0, 0, 0, 0, 0, 2, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("hungary_black_army", "Hungary Black Army", Land, LandCombat, LightCavalry, Tech("castles"), 205, 5, 2, 3, 49, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "synthetic_materials", "cavalry", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("hungary_huszar", "Hungary Huszar", Land, LandCombat, LightCavalry, Tech("military_science"), 335, 5, 2, 5, 65, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "", "helicopter", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!("inca_warakaq", "Inca Warakaq", Land, LandCombat, Recon, Tech("machinery"), 165, 3, 2, 2, 20, 40, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "ranger", [can_attack_after_moving, unique]);
    unit!("mali_mandekalu_cavalry", "Mali Mandekalu Cavalry", Land, LandCombat, HeavyCavalry, Tech("stirrups"), 220, 4, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "composites", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique, protects_traders]);
    unit!("maori_toa", "Maori Toa", Land, LandCombat, Melee, Tech("construction"), 120, 2, 2, 0, 38, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("ottoman_barbary_corsair", "Ottoman Barbary Corsair", Sea, Naval, NavalRaider, Civic("medieval_faires"), 240, 4, 2, 3, 40, 50, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "lasers", "submarine", [exerts_zoc, can_attack_after_moving, can_enter_ocean, unique]);
    unit!("phoenicia_bireme", "Phoenicia Bireme", Sea, Naval, NavalMelee, Tech("sailing"), 65, 4, 2, 1, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "steam_power", "caravel", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique, protects_traders]);
    unit!("suleiman_janissary", "Suleiman Janissary", Land, LandCombat, Melee, Tech("gunpowder"), 120, 2, 2, 4, 60, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "advanced_ballistics", "line_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!("sweden_carolean", "Sweden Carolean", Land, LandCombat, AntiCavalry, Tech("metal_casting"), 250, 3, 2, 3, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combined_arms", "at_crew", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    for (i, key) in upgrades.into_iter().enumerate() {
        if !key.is_empty() {
            r.units[i].upgrade_to = Some(r.units.iter().find(|u| u.key == key).expect("upgrade target").kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::stock_rules;

    #[test]
    fn roster_is_dense_and_upgrade_chains_terminate() {
        let (r, ids) = stock_rules();
        assert_eq!(r.units.len(), 124);
        assert!(r.unit(ids.siege_tower).flags.siege_tower);
        assert!(r.unit(ids.battering_ram).flags.ram);
        for (i, unit) in r.units.iter().enumerate() {
            assert_eq!(i, unit.kind.index());
            assert!(!r.units[..i].iter().any(|d| d.key == unit.key));
            assert_eq!(
                r.trainable_units.contains(&unit.kind),
                unit.cost > 0
                    && !unit.flags.unique
                    && !unit.flags.untrainable
                    && !unit.flags.faith_purchase
            );
            if unit.resource_upkeep > 0 || unit.resource_cost > 0 {
                assert!(unit.prereq_resource.is_some());
            }
            let mut next = unit.upgrade_to;
            for _ in 0..r.units.len() {
                let Some(id) = next else { break };
                next = r.unit(id).upgrade_to;
            }
            assert_eq!(next, None, "cycle at {}", unit.key);
        }
    }
}
