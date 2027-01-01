//! Stock unit data, including the base game and both expansions.
//! Rows are in stable ID order. Resolve forward upgrade references once at compile time.
use crate::{
    AbilityTags as Tags, Domain, Era, FormationClass, Ruleset, UnitClass, UnitDef, UnitFlags,
};
use c6_core::UnitKind;

impl UnitDef {
    /// UnitProduction indexes the compact Units_XP2 list with a Units
    /// index. These are the maintenance rows of that list in XP2 order,
    /// independent of the unit's actual strategic resource requirements.
    pub fn ai_maintenance(&self) -> Option<c6_core::ResourceKind> {
        use c6_core::ResourceKind::*;
        // The Teddy persona pack moves the Rough Rider after the base
        // units. AT Crew consequently reads row 74 (Minas Geraes).
        let index = match self.collection_index {
            65 => return None,
            66..=76 => self.collection_index - 1,
            i => i,
        };
        Some(match index {
            45 | 46 | 74 => Coal,
            47..=52 | 56..=58 | 61 => Oil,
            53..=55 | 59 | 60 | 75 => Aluminum,
            62 => Uranium,
            _ => return None,
        })
    }

    /// OPPONENT_IS_CAVALRY_UNIT_REQUIREMENTS uses promotion classes for
    /// mounted melee and a tag for ranged cavalry, including other civs' units.
    pub fn cavalry_opponent(&self) -> bool {
        self.flags.ability_tags.matches(Tags::RANGED_CAVALRY)
            || matches!(
                self.promotion_class,
                UnitClass::LightCavalry | UnitClass::HeavyCavalry
            )
    }

    /// Ability grants check unit tags, unlike a promotion-class test.
    pub fn cavalry_ability_class(&self) -> bool {
        self.flags
            .ability_tags
            .matches(Tags::MOUNTED.or(Tags::RANGED_CAVALRY))
    }

    /// Unit::Manager::GetEra uses the prerequisite's collection index, but
    /// falls back to the one-based start chronology as a zero-based index.
    pub fn training_era(&self, start: Era) -> Era {
        if self.prereq_tech.is_some() || self.prereq_civic.is_some() {
            return self.era;
        }
        use Era::*;
        [
            Classical,
            Medieval,
            Renaissance,
            Industrial,
            Modern,
            Atomic,
            Information,
            Future,
        ][start.start() as usize]
    }

    /// XP2 excludes non-formation units from the player's trained strength records.
    pub fn can_form_military_formation(&self) -> bool {
        self.is_combat()
            && matches!(
                self.formation,
                FormationClass::LandCombat | FormationClass::Naval
            )
            && self.promotion_class != UnitClass::GiantDeathRobot
    }

    /// Stock XP2 excludes civilians, religious and support units, rock bands
    /// and giant death robots. Spies have a promotion class of their own.
    pub fn earns_experience(&self) -> bool {
        !matches!(
            self.promotion_class,
            UnitClass::Civilian
                | UnitClass::Religious
                | UnitClass::Apostle
                | UnitClass::Support
                | UnitClass::RockBand
                | UnitClass::GiantDeathRobot
        )
    }
}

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
    // XP2 collection position, identity and unlock, economics and movement, combat stats, charges,
    // training costs and resource upkeep, obsolescence, upgrade, capabilities.
    macro_rules! unit {
        ($index:literal, $key:literal, $name:literal, $domain:ident, $formation:ident, $class:ident, $unlock:expr,
         $cost:literal, $moves:literal, $sight:literal, $maintenance:literal,
         $melee:literal, $ranged:literal, $bombard:literal, $range:literal, $aa:literal,
         $slots:literal, $religion:literal, $charges:literal, $progression:literal, $pop:literal,
         $res:literal, $need:literal, $upkeep:literal, $obsolete:literal, $upgrade:literal,
         [$($flag:ident),*] $(, $rebel:ident)?) => {{
            let flags = UnitFlags {
                bypass_combat: $key == "spec_ops" || matches!(Domain::$domain, Domain::Air),
                unobstructed_view: matches!(Domain::$domain, Domain::Air) || matches!($key, "observation_balloon" | "drone"),
                observation: matches!($key, "observation_balloon" | "drone"),
                drone: $key == "drone",
                grants_land_movement: $key == "supply_convoy",
                forward_observer: matches!($key, "khmer_domrey" | "catapult" | "trebuchet" | "bombard" | "artillery" | "rocket_artillery"),
                targeting_assist: matches!($key, "artillery" | "rocket_artillery"),
                ordu_ranged_cavalry: $key=="mongolian_keshig",
                ability_tags: Tags::stock($key, UnitClass::$class),
                anti_air_class: matches!($key, "antiair_gun" | "mobile_sam" | "destroyer" | "battleship" | "missile_cruiser" | "brazilian_minas_geraes"),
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
                civilization_replacement: None, combat_capture: None,
                great_person: $key.starts_with("great_") || $key=="comandante_general",
                collection_index: $index,
                rebel_role: unit!(@role $($rebel)?),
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
                    "lahore_nihang" => UnitClass::Nihang,
                    "rock_band" => UnitClass::RockBand,
                    "giant_death_robot" => UnitClass::GiantDeathRobot,
                    _ => UnitClass::$class,
                },
                kind: UnitKind::new(r.units.len() as u16), key: $key.into(), name: $name.into(),
                era, domain: Domain::$domain, formation: FormationClass::$formation, class: UnitClass::$class,
                cost: $cost, base_movement: $moves, sight: $sight, maintenance: $maintenance,
                melee: $melee, ranged: $ranged, bombard: $bombard, range: $range, anti_air: $aa,
                air_slots: $slots, religious_strength: $religion, wonder_training:None, religious_heal:if $key=="guru"{40}else{0},
                religion_evict_percent: match $key {"missionary"=>10,"apostle"=>25,"inquisitor"=>75,_=>0},
                prereq_building:match $key {"military_engineer"=>Some("armory"),"archaeologist"=>Some("museum_artifact"),"missionary"=>Some("shrine"),"apostle"|"inquisitor"|"guru"|"warrior_monk"=>Some("temple"),_=>None}.map(|key|r.buildings.iter().find(|b|b.key==key).expect("unit building prerequisite").kind),
                blast_resistance: if $key=="giant_death_robot" {50} else {0},
                fallout_resistance: if $key=="giant_death_robot" {100} else {0},
                build_charges: matches!($key,"builder"|"military_engineer"|"roman_legion"|"portuguese_nau"|"maori_toa"),
                charges: $charges,
                cost_progression: $progression, population_cost: $pop,
                progress_target_percent: matches!($key,"trader"|"lahore_nihang").then_some(400),
                city_state_unlock: ($key=="lahore_nihang").then_some(crate::CityState::Lahore),
                faith_cost: if flags.faith_purchase { 2*$cost } else { 0 },
                prereq_tech, prereq_civic,
                prereq_resource: (!$res.is_empty()).then(|| r.resources.iter()
                    .find(|res| res.key == $res).expect("unit resource").kind),
                resource_cost: $need, resource_upkeep: $upkeep,
                obsolete_tech: (!$obsolete.is_empty()).then(|| tech($obsolete).kind),
                obsolete_civic: matches!($key,"battering_ram"|"siege_tower").then(||
                    r.civics.iter().find(|c|c.key=="civil_engineering").expect("unit obsolescence civic").kind),
                upgrade_to: None, flags, modifiers: Vec::new(),
            });
            upgrades.push($upgrade);
        }};
        (@role) => { None };
        (@role $tag:ident) => { Some(crate::barbarians::RecruitTag::$tag) };
    }
    // Full XP2 collection with the Teddy persona pack. Its Rough Rider
    // loads after the expansion units. Preserve gaps for unmodeled DLC
    // entries and keep declaration order (the stable UnitKind IDs).
    unit!(0, "settler", "Settler", Land, Civilian, Civilian, Start, 80, 2, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 30, 1, "", 0, 0, "", "", [can_found_city, capturable_civilian]);
    unit!(1, "builder", "Builder", Land, Civilian, Civilian, Start, 50, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 3, 4, 0, "", 0, 0, "", "", [can_improve, capturable_civilian]);
    unit!(20, "scout", "Scout", Land, LandCombat, Recon, Start, 30, 3, 2, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "skirmisher", [explorer, exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(21, "warrior", "Warrior", Land, LandCombat, Melee, Start, 40, 2, 2, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "gunpowder", "swordsman", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(22, "slinger", "Slinger", Land, LandCombat, Ranged, Start, 35, 2, 2, 0, 5, 15, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "machinery", "archer", [can_attack_after_moving], Ranged);
    unit!(28, "archer", "Archer", Land, LandCombat, Ranged, Tech("archery"), 60, 2, 2, 1, 15, 25, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving], Ranged);
    unit!(29, "spearman", "Spearman", Land, LandCombat, AntiCavalry, Tech("bronze_working"), 65, 2, 2, 1, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "metal_casting", "pikeman", [exerts_zoc, can_capture_cities, can_attack_after_moving], AntiCavalry);
    unit!(30, "heavy_chariot", "Heavy Chariot", Land, LandCombat, HeavyCavalry, Tech("wheel"), 65, 2, 2, 1, 28, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combustion", "knight", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(34, "horseman", "Horseman", Land, LandCombat, LightCavalry, Tech("horseback_riding"), 80, 4, 2, 2, 36, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 20, 0, "synthetic_materials", "courser", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(33, "swordsman", "Swordsman", Land, LandCombat, Melee, Tech("iron_working"), 90, 2, 2, 2, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(38, "catapult", "Catapult", Land, LandCombat, Siege, Tech("engineering"), 120, 2, 2, 2, 25, 0, 35, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "steel", "trebuchet", [], Ranged);
    unit!(44, "knight", "Knight", Land, LandCombat, HeavyCavalry, Tech("stirrups"), 220, 4, 2, 4, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "composites", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(47, "crossbowman", "Crossbowman", Land, LandCombat, Ranged, Tech("machinery"), 180, 2, 2, 3, 30, 40, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "field_cannon", [can_attack_after_moving], Ranged);
    unit!(51, "musketman", "Musketman", Land, LandCombat, Melee, Tech("gunpowder"), 240, 2, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "advanced_ballistics", "line_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(69, "infantry", "Infantry", Land, LandCombat, Melee, Tech("replaceable_parts"), 430, 2, 2, 6, 75, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "mechanized_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(26, "galley", "Galley", Sea, Naval, NavalMelee, Tech("sailing"), 65, 3, 2, 1, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "steam_power", "caravel", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(53, "caravel", "Caravel", Sea, Naval, NavalMelee, Tech("cartography"), 240, 4, 3, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combined_arms", "ironclad", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(2, "trader", "Trader", Land, Civilian, Civilian, Civic("foreign_trade"), 40, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, is_trader, ignores_closed_borders]);
    unit!(3, "missionary", "Missionary", Land, Civilian, Religious, Start, 75, 4, 2, 0, 0, 0, 0, 0, 0, 0, 100, 3, 6, 0, "", 0, 0, "", "", [ignores_closed_borders, can_spread_religion, untrainable, faith_purchase]);
    unit!(4, "apostle", "Apostle", Land, Civilian, Religious, Start, 200, 4, 2, 0, 0, 0, 0, 0, 0, 0, 110, 3, 15, 0, "", 0, 0, "", "", [evangelize_belief, launch_inquisition, theological_attack, ignores_closed_borders, can_spread_religion, untrainable, faith_purchase]);
    unit!(13, "great_prophet", "Great Prophet", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, can_found_religion, untrainable]);
    unit!(9, "great_general", "Great General", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(5, "inquisitor", "Inquisitor", Land, Civilian, Religious, Start, 75, 4, 2, 0, 0, 0, 0, 0, 0, 0, 75, 3, 6, 0, "", 0, 0, "", "", [requires_inquisition, theological_attack, untrainable, faith_purchase]);
    unit!(6, "guru", "Guru", Land, Civilian, Religious, Start, 120, 4, 2, 0, 0, 0, 0, 0, 0, 0, 90, 3, 12, 0, "", 0, 0, "", "", [ignores_closed_borders, untrainable, faith_purchase]);
    unit!(7, "warrior_monk", "Warrior Monk", Land, LandCombat, Melee, Start, 100, 3, 2, 2, 40, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, untrainable, faith_purchase]);
    unit!(8, "archaeologist", "Archaeologist", Land, Civilian, Civilian, Civic("natural_history"), 400, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!(10, "great_admiral", "Great Admiral", Sea, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(11, "great_engineer", "Great Engineer", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(12, "great_merchant", "Great Merchant", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(14, "great_scientist", "Great Scientist", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(15, "great_writer", "Great Writer", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(16, "great_artist", "Great Artist", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(17, "great_musician", "Great Musician", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable]);
    unit!(18, "spy", "Spy", Land, Civilian, Civilian, Start, 225, 1, 3, 4, 0, 0, 0, 0, 0, 0, 0, 0, 75, 0, "", 0, 0, "", "", [ignores_closed_borders, spy]);
    unit!(19, "naturalist", "Naturalist", Land, Civilian, Civilian, Civic("conservation"), 300, 4, 3, 0, 0, 0, 0, 0, 0, 0, 0, 1, 50, 0, "", 0, 0, "", "", [untrainable, faith_purchase, can_create_park]);
    unit!(23, "barbarian_horseman", "Barbarian Horseman", Land, LandCombat, LightCavalry, Start, 40, 3, 2, 1, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(24, "barbarian_horse_archer", "Barbarian Horse Archer", Land, LandCombat, Ranged, Start, 35, 3, 2, 1, 10, 15, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving, unique], Ranged);
    unit!(25, "sumerian_war_cart", "Sumerian War Cart", Land, LandCombat, HeavyCavalry, Start, 55, 3, 2, 0, 30, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "stirrups", "knight", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(27, "norwegian_longship", "Norwegian Longship", Sea, Naval, NavalMelee, Tech("sailing"), 65, 3, 2, 1, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "electricity", "caravel", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(31, "battering_ram", "Battering Ram", Land, Support, Support, Tech("masonry"), 65, 2, 2, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "siege_tower", [ram]);
    unit!(32, "greek_hoplite", "Greek Hoplite", Land, LandCombat, AntiCavalry, Tech("bronze_working"), 65, 2, 2, 1, 28, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "metal_casting", "pikeman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique], AntiCavalry);
    unit!(35, "scythian_horse_archer", "Scythian Horse Archer", Land, LandCombat, Ranged, Tech("horseback_riding"), 100, 4, 2, 2, 20, 25, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving, unique], Ranged);
    unit!(36, "roman_legion", "Roman Legion", Land, LandCombat, Melee, Tech("iron_working"), 110, 2, 2, 2, 40, 0, 0, 0, 0, 0, 0, 1, 0, 0, "iron", 10, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(37, "kongo_shield_bearer", "Kongo Shield Bearer", Land, LandCombat, Melee, Tech("iron_working"), 110, 2, 2, 2, 38, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 5, 0, "replaceable_parts", "man_at_arms", [ignores_woods, exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(39, "siege_tower", "Siege Tower", Land, Support, Support, Tech("machinery"), 100, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "medic", [siege_tower]);
    unit!(40, "quadrireme", "Quadrireme", Sea, Naval, NavalRanged, Tech("shipbuilding"), 120, 3, 2, 2, 20, 25, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "steel", "frigate", [exerts_zoc, can_attack_after_moving]);
    unit!(41, "egyptian_chariot_archer", "Egyptian Chariot Archer", Land, LandCombat, Ranged, Tech("wheel"), 90, 2, 2, 1, 25, 35, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving, unique], Ranged);
    unit!(42, "japanese_samurai", "Japanese Samurai", Land, LandCombat, Melee, Civic("feudalism"), 160, 2, 2, 3, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(43, "norwegian_berserker", "Norwegian Berserker", Land, LandCombat, Melee, Tech("military_tactics"), 160, 2, 2, 3, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(45, "indian_varu", "Indian Varu", Land, LandCombat, HeavyCavalry, Tech("horseback_riding"), 120, 2, 3, 2, 40, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combustion", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(46, "arabian_mamluk", "Arabian Mamluk", Land, LandCombat, HeavyCavalry, Tech("stirrups"), 220, 4, 2, 4, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "composites", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(48, "chinese_crouching_tiger", "Chinese Crouching Tiger", Land, LandCombat, Ranged, Tech("machinery"), 140, 2, 2, 3, 30, 50, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "field_cannon", [can_attack_after_moving, unique], Ranged);
    unit!(49, "military_engineer", "Military Engineer", Land, Support, Support, Tech("military_engineering"), 170, 2, 2, 2, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, "", 0, 0, "", "", [engineer]);
    unit!(50, "pikeman", "Pikeman", Land, LandCombat, AntiCavalry, Tech("military_tactics"), 180, 2, 2, 2, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "composites", "pike_and_shot", [exerts_zoc, can_capture_cities, can_attack_after_moving], AntiCavalry);
    unit!(52, "spanish_conquistador", "Spanish Conquistador", Land, LandCombat, Melee, Tech("gunpowder"), 250, 2, 2, 4, 58, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "advanced_ballistics", "line_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(54, "bombard", "Bombard", Land, LandCombat, Siege, Tech("metal_casting"), 280, 2, 2, 4, 45, 0, 55, 2, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "guidance_systems", "artillery", [], Ranged);
    unit!(55, "frigate", "Frigate", Sea, Naval, NavalRanged, Tech("square_rigging"), 280, 4, 2, 5, 45, 55, 0, 2, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "lasers", "battleship", [exerts_zoc, can_attack_after_moving]);
    unit!(56, "privateer", "Privateer", Sea, Naval, NavalRaider, Civic("mercantilism"), 280, 4, 2, 4, 40, 50, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "lasers", "submarine", [exerts_zoc, can_attack_after_moving]);
    unit!(57, "english_seadog", "English Seadog", Sea, Naval, NavalRaider, Civic("mercantilism"), 280, 4, 2, 4, 40, 55, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "telecommunications", "submarine", [exerts_zoc, can_attack_after_moving, unique]);
    unit!(58, "field_cannon", "Field Cannon", Land, LandCombat, Ranged, Tech("ballistics"), 330, 2, 2, 5, 50, 60, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "telecommunications", "machine_gun", [can_attack_after_moving], Ranged);
    unit!(59, "cavalry", "Cavalry", Land, LandCombat, LightCavalry, Tech("military_science"), 330, 5, 2, 5, 62, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 20, 0, "", "helicopter", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(60, "russian_cossack", "Russian Cossack", Land, LandCombat, LightCavalry, Tech("military_science"), 340, 5, 2, 5, 67, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "", "helicopter", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(61, "english_redcoat", "English Redcoat", Land, LandCombat, Melee, Tech("military_science"), 360, 2, 2, 5, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "", "infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(62, "french_garde_imperiale", "French Garde Imperiale", Land, LandCombat, Melee, Tech("military_science"), 360, 2, 2, 5, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "", "infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(63, "medic", "Medic", Land, Support, Support, Tech("sanitation"), 370, 2, 2, 5, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "supply_convoy", []);
    unit!(64, "ironclad", "Ironclad", Sea, Naval, NavalMelee, Tech("steam_power"), 380, 5, 3, 5, 70, 0, 0, 0, 0, 0, 0, 0, 0, 0, "coal", 1, 1, "", "destroyer", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(65, "american_rough_rider", "American Rough Rider", Land, LandCombat, HeavyCavalry, Tech("ballistics"), 385, 5, 2, 2, 67, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combustion", "tank", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(66, "ranger", "Ranger", Land, LandCombat, Recon, Tech("rifling"), 380, 3, 2, 5, 45, 60, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "spec_ops", [can_attack_after_moving], Ranged);
    unit!(67, "observation_balloon", "Observation Balloon", Land, Support, Support, Tech("flight"), 240, 2, 3, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "drone", []);
    unit!(68, "biplane", "Biplane", Air, Air, AirFighter, Tech("flight"), 430, 6, 4, 6, 80, 75, 0, 4, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "fighter", [can_attack_after_moving]);
    unit!(70, "artillery", "Artillery", Land, LandCombat, Siege, Tech("steel"), 430, 2, 2, 6, 60, 0, 80, 2, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "rocket_artillery", [], Ranged);
    unit!(71, "battleship", "Battleship", Sea, Naval, NavalRanged, Tech("refining"), 430, 5, 2, 6, 60, 70, 0, 3, 90, 0, 0, 0, 0, 0, "coal", 1, 1, "", "missile_cruiser", [exerts_zoc, can_attack_after_moving]);
    unit!(72, "brazilian_minas_geraes", "Brazilian Minas Geraes", Sea, Naval, NavalRanged, Civic("nationalism"), 430, 5, 2, 6, 70, 80, 0, 3, 95, 0, 0, 0, 0, 0, "coal", 1, 1, "", "missile_cruiser", [exerts_zoc, can_attack_after_moving, unique]);
    unit!(73, "submarine", "Submarine", Sea, Naval, NavalRaider, Tech("electricity"), 480, 3, 2, 6, 65, 75, 0, 2, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "nuclear_submarine", [can_attack_after_moving]);
    unit!(74, "german_uboat", "German Uboat", Sea, Naval, NavalRaider, Tech("electricity"), 430, 3, 3, 6, 65, 75, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "nuclear_submarine", [can_attack_after_moving, unique]);
    unit!(75, "at_crew", "AT Crew", Land, LandCombat, AntiCavalry, Tech("chemistry"), 400, 2, 2, 4, 75, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "modern_at", [exerts_zoc, can_capture_cities, can_attack_after_moving], AntiCavalry);
    unit!(76, "tank", "Tank", Land, LandCombat, HeavyCavalry, Tech("combustion"), 480, 4, 2, 6, 85, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "modern_armor", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(77, "fighter", "Fighter", Air, Air, AirFighter, Tech("advanced_flight"), 520, 8, 4, 7, 100, 100, 0, 5, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "jet_fighter", [can_attack_after_moving]);
    unit!(78, "american_p51", "American P51", Air, Air, AirFighter, Tech("advanced_flight"), 520, 10, 4, 7, 105, 105, 0, 5, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "jet_fighter", [can_attack_after_moving, unique]);
    unit!(79, "bomber", "Bomber", Air, Air, AirBomber, Tech("advanced_flight"), 560, 10, 4, 7, 85, 0, 110, 10, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "jet_bomber", [can_attack_after_moving, wmd_capable]);
    unit!(80, "antiair_gun", "Antiair Gun", Land, Support, Support, Tech("advanced_ballistics"), 455, 2, 2, 2, 0, 0, 0, 1, 90, 0, 0, 0, 0, 0, "", 0, 0, "", "mobile_sam", []);
    unit!(81, "machine_gun", "Machine Gun", Land, LandCombat, Ranged, Tech("advanced_ballistics"), 540, 2, 2, 6, 70, 85, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving], Ranged);
    unit!(82, "aircraft_carrier", "Aircraft Carrier", Sea, Naval, NavalCarrier, Tech("combined_arms"), 540, 3, 2, 7, 65, 0, 0, 0, 0, 2, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(83, "destroyer", "Destroyer", Sea, Naval, NavalMelee, Tech("combined_arms"), 540, 4, 3, 7, 85, 0, 0, 0, 90, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(84, "helicopter", "Helicopter", Land, LandCombat, LightCavalry, Tech("synthetic_materials"), 600, 4, 3, 7, 86, 0, 0, 0, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "", [ignores_rivers, exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(85, "nuclear_submarine", "Nuclear Submarine", Sea, Naval, NavalRaider, Tech("telecommunications"), 680, 4, 2, 8, 80, 85, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving, wmd_capable]);
    unit!(86, "mechanized_infantry", "Mechanized Infantry", Land, LandCombat, Melee, Tech("satellites"), 650, 3, 2, 8, 85, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(87, "rocket_artillery", "Rocket Artillery", Land, LandCombat, Siege, Tech("guidance_systems"), 680, 3, 3, 8, 70, 0, 100, 3, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [], Ranged);
    unit!(88, "mobile_sam", "Mobile SAM", Land, Support, Support, Tech("guidance_systems"), 590, 3, 2, 4, 0, 0, 0, 1, 100, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!(89, "jet_fighter", "Jet Fighter", Air, Air, AirFighter, Tech("lasers"), 650, 10, 5, 8, 110, 110, 0, 6, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "", [can_attack_after_moving]);
    unit!(90, "jet_bomber", "Jet Bomber", Air, Air, AirBomber, Tech("stealth_technology"), 700, 15, 5, 8, 90, 0, 120, 15, 0, 0, 0, 0, 0, 0, "aluminum", 1, 1, "", "", [can_attack_after_moving, wmd_capable]);
    unit!(91, "missile_cruiser", "Missile Cruiser", Sea, Naval, NavalRanged, Tech("lasers"), 680, 5, 3, 8, 75, 90, 0, 3, 110, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_attack_after_moving]);
    unit!(92, "modern_at", "Modern AT", Land, LandCombat, AntiCavalry, Tech("composites"), 580, 3, 2, 8, 85, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving], AntiCavalry);
    unit!(93, "modern_armor", "Modern Armor", Land, LandCombat, HeavyCavalry, Tech("composites"), 680, 4, 2, 8, 95, 0, 0, 0, 0, 0, 0, 0, 0, 0, "oil", 1, 1, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(94, "man_at_arms", "Man-at-Arms", Land, LandCombat, Melee, Tech("apprenticeship"), 160, 2, 2, 3, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(95, "line_infantry", "Line Infantry", Land, LandCombat, Melee, Tech("military_science"), 360, 2, 2, 5, 65, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 20, 0, "satellites", "infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(96, "trebuchet", "Trebuchet", Land, LandCombat, Siege, Tech("military_engineering"), 200, 2, 2, 3, 35, 0, 45, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "steel", "bombard", [], Ranged);
    unit!(114, "spec_ops", "Spec Ops", Land, LandCombat, Recon, Tech("plastics"), 520, 3, 2, 7, 60, 65, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [can_attack_after_moving, paradrop], Ranged);
    unit!(115, "drone", "Drone", Land, Support, Support, Tech("computers"), 420, 3, 5, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!(116, "pike_and_shot", "Pike and Shot", Land, LandCombat, AntiCavalry, Tech("metal_casting"), 250, 2, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combined_arms", "at_crew", [exerts_zoc, can_capture_cities, can_attack_after_moving], AntiCavalry);
    unit!(117, "supply_convoy", "Supply Convoy", Land, Support, Support, Tech("combustion"), 450, 4, 2, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", []);
    unit!(106, "zulu_impi", "Zulu Impi", Land, LandCombat, AntiCavalry, Tech("military_tactics"), 125, 2, 2, 1, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "composites", "pike_and_shot", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique], AntiCavalry);
    unit!(107, "korean_hwacha", "Korean Hwacha", Land, LandCombat, Ranged, Tech("gunpowder"), 250, 2, 2, 3, 45, 60, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "machine_gun", [unique], Ranged);
    unit!(108, "scottish_highlander", "Scottish Highlander", Land, LandCombat, Recon, Tech("rifling"), 380, 3, 2, 5, 50, 65, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "spec_ops", [exerts_zoc, can_attack_after_moving, unique], Ranged);
    unit!(109, "de_zeven_provincien", "De Zeven Provincien", Sea, Naval, NavalRanged, Tech("square_rigging"), 280, 4, 2, 5, 50, 60, 0, 2, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "lasers", "battleship", [exerts_zoc, can_attack_after_moving, unique]);
    unit!(110, "mongolian_keshig", "Mongolian Keshig", Land, LandCombat, Ranged, Tech("stirrups"), 160, 4, 2, 3, 35, 45, 0, 2, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "advanced_ballistics", "field_cannon", [can_attack_after_moving, unique], Ranged);
    unit!(111, "georgian_khevsureti", "Georgian Khevsureti", Land, LandCombat, Melee, Tech("military_tactics"), 160, 2, 2, 3, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "replaceable_parts", "musketman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(112, "mapuche_malon_raider", "Mapuche Malon Raider", Land, LandCombat, LightCavalry, Tech("gunpowder"), 230, 4, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "cavalry", [advanced_pillaging, exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(113, "cree_okihtcitaw", "Cree Okihtcitaw", Land, LandCombat, Recon, Start, 40, 3, 2, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "skirmisher", [free_promotion, exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(118, "skirmisher", "Skirmisher", Land, LandCombat, Recon, Tech("machinery"), 150, 3, 2, 2, 20, 30, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "ranger", [can_attack_after_moving], Ranged);
    unit!(119, "courser", "Courser", Land, LandCombat, LightCavalry, Tech("castles"), 200, 5, 2, 3, 46, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 20, 0, "synthetic_materials", "cavalry", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(120, "cuirassier", "Cuirassier", Land, LandCombat, HeavyCavalry, Tech("ballistics"), 330, 4, 2, 5, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 20, 0, "combustion", "tank", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc]);
    unit!(121, "giant_death_robot", "Giant Death Robot", Land, LandCombat, Melee, Tech("robotics"), 1500, 5, 3, 15, 130, 120, 0, 3, 90, 0, 0, 0, 0, 0, "uranium", 1, 3, "", "", [major_civ_only, fights_embarked, exerts_zoc, can_capture_cities, can_attack_after_moving]);
    unit!(122, "rock_band", "Rock Band", Land, Civilian, Civilian, Civic("cold_war"), 300, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 50, 0, "", 0, 0, "", "", [ignores_closed_borders, untrainable, faith_purchase]);
    unit!(123, "canada_mountie", "Canada Mountie", Land, LandCombat, LightCavalry, Civic("conservation"), 290, 5, 4, 3, 62, 0, 0, 0, 0, 0, 0, 2, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, can_create_park, unique]);
    unit!(124, "hungary_black_army", "Hungary Black Army", Land, LandCombat, LightCavalry, Tech("castles"), 205, 5, 2, 3, 49, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "synthetic_materials", "cavalry", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(125, "hungary_huszar", "Hungary Huszar", Land, LandCombat, LightCavalry, Tech("military_science"), 335, 5, 2, 5, 65, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "", "helicopter", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(126, "inca_warakaq", "Inca Warakaq", Land, LandCombat, Recon, Tech("machinery"), 165, 3, 2, 2, 20, 40, 0, 1, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "ranger", [can_attack_after_moving, unique], Ranged);
    unit!(127, "mali_mandekalu_cavalry", "Mali Mandekalu Cavalry", Land, LandCombat, HeavyCavalry, Tech("stirrups"), 220, 4, 2, 4, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "composites", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique, protects_traders]);
    unit!(128, "maori_toa", "Maori Toa", Land, LandCombat, Melee, Tech("construction"), 120, 2, 2, 0, 38, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(129, "ottoman_barbary_corsair", "Ottoman Barbary Corsair", Sea, Naval, NavalRaider, Civic("medieval_faires"), 240, 4, 2, 3, 40, 50, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "lasers", "submarine", [exerts_zoc, can_attack_after_moving, unique]);
    unit!(130, "phoenicia_bireme", "Phoenicia Bireme", Sea, Naval, NavalMelee, Tech("sailing"), 65, 4, 2, 1, 35, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "steam_power", "caravel", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique, protects_traders]);
    unit!(131, "suleiman_janissary", "Suleiman Janissary", Land, LandCombat, Melee, Tech("gunpowder"), 120, 2, 2, 4, 60, 0, 0, 0, 0, 0, 0, 0, 0, 0, "niter", 10, 0, "advanced_ballistics", "line_infantry", [free_promotion, exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(132, "sweden_carolean", "Sweden Carolean", Land, LandCombat, AntiCavalry, Tech("metal_casting"), 250, 3, 2, 3, 55, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "combined_arms", "at_crew", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique], AntiCavalry);
    unit!(99, "khmer_domrey", "Domrey", Land, LandCombat, Siege, Tech("military_engineering"), 200, 2, 2, 3, 40, 0, 50, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "guidance_systems", "bombard", [exerts_zoc, can_attack_after_moving, unique], Ranged);
    unit!(98, "indonesian_jong", "Jong", Sea, Naval, NavalRanged, Civic("mercenaries"), 300, 5, 2, 5, 45, 55, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "lasers", "battleship", [exerts_zoc, can_attack_after_moving, unique]);
    unit!(134, "lahore_nihang", "Nihang", Land, LandCombat, Melee, Start, 100, 2, 2, 2, 25, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "", [exerts_zoc, can_capture_cities, can_attack_after_moving, untrainable, faith_purchase, unique]);
    unit!(105, "digger", "Digger", Land, LandCombat, Melee, Tech("replaceable_parts"), 430, 2, 2, 6, 78, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "", "mechanized_infantry", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(97, "aztec_eagle_warrior", "Eagle Warrior", Land, LandCombat, Melee, Start, 65, 2, 2, 0, 28, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "gunpowder", "swordsman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(100, "polish_hussar", "Winged Hussar", Land, LandCombat, HeavyCavalry, Civic("mercantilism"), 330, 4, 2, 5, 64, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "combustion", "tank", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique, force_retreat]);
    unit!(104, "persian_immortal", "Immortal", Land, LandCombat, Melee, Tech("iron_working"), 100, 2, 2, 2, 35, 25, 0, 2, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(102, "macedonian_hypaspist", "Hypaspist", Land, LandCombat, Melee, Tech("iron_working"), 100, 2, 2, 2, 38, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 5, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(103, "macedonian_hetairoi", "Hetairoi", Land, LandCombat, HeavyCavalry, Tech("horseback_riding"), 100, 4, 2, 2, 36, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "replaceable_parts", "knight", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique, free_promotion, basilikoi_cavalry]);
    unit!(142, "babylonian_sabum_kibittum", "Sabum Kibittum", Land, LandCombat, Melee, Start, 35, 3, 3, 0, 17, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "gunpowder", "swordsman", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(143, "portuguese_nau", "Nau", Sea, Naval, NavalMelee, Tech("cartography"), 240, 4, 3, 2, 55, 0, 0, 0, 0, 0, 0, 2, 0, 0, "", 0, 0, "combined_arms", "ironclad", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique, free_promotion]);
    unit!(139, "gaul_gaesatae", "Gaesatae", Land, LandCombat, Melee, Start, 60, 2, 2, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, "", 0, 0, "replaceable_parts", "man_at_arms", [exerts_zoc, can_capture_cities, can_attack_after_moving, unique]);
    unit!(140, "vietnamese_voi_chien", "Voi Chiến", Land, LandCombat, Ranged, Tech("machinery"), 200, 3, 3, 3, 35, 40, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "advanced_ballistics", "field_cannon", [can_attack_after_moving, unique], Ranged);
    unit!(101, "nubian_pitati", "Pítati Archer", Land, LandCombat, Ranged, Tech("archery"), 70, 3, 2, 1, 17, 30, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving, unique], Ranged);
    unit!(133, "mayan_hulche", "Hul’che", Land, LandCombat, Ranged, Tech("archery"), 60, 2, 2, 1, 15, 28, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "ballistics", "crossbowman", [can_attack_after_moving, unique], Ranged);
    unit!(136, "colombian_llanero", "Llanero", Land, LandCombat, LightCavalry, Tech("military_science"), 330, 5, 2, 2, 62, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 20, 0, "", "helicopter", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(137, "byzantine_dromon", "Dromon", Sea, Naval, NavalRanged, Tech("shipbuilding"), 120, 3, 2, 2, 20, 25, 0, 2, 0, 0, 0, 0, 0, 0, "", 0, 0, "steel", "frigate", [exerts_zoc, can_attack_after_moving, unique]);
    unit!(141, "ethiopian_oromo_cavalry", "Oromo Cavalry", Land, LandCombat, LightCavalry, Tech("castles"), 200, 5, 3, 3, 48, 0, 0, 0, 0, 0, 0, 0, 0, 0, "horses", 10, 0, "synthetic_materials", "cavalry", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    unit!(135, "comandante_general", "Comandante General", Land, Civilian, Civilian, Start, 1, 4, 2, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, "", 0, 0, "", "", [can_transfer_to_city, untrainable, unique]);
    unit!(138, "byzantine_tagma", "Tagma", Land, LandCombat, HeavyCavalry, Civic("divine_right"), 220, 4, 2, 4, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, "iron", 10, 0, "composites", "cuirassier", [exerts_zoc, can_capture_cities, can_attack_after_moving, ignores_zoc, unique]);
    for (key, civ, base) in [
        ("colombian_llanero", crate::Civilization::GranColombia, "cavalry"),
        ("byzantine_dromon", crate::Civilization::Byzantium, "quadrireme"),
        ("ethiopian_oromo_cavalry", crate::Civilization::Ethiopia, "courser"),
    ] {
        let base=r.units.iter().find(|u|u.key==base).unwrap().kind;
        r.units.iter_mut().find(|u|u.key==key).unwrap().civilization_replacement=Some((civ,base));
    }
    let general=r.units.iter().find(|u|u.key=="great_general").unwrap().kind;
    let builder = r.units.iter().find(|u|u.key=="builder").unwrap().kind;
    for unit in &mut r.units {
        // The two chariot ability tags are independent of promotion class.
        let tags = unit.flags.ability_tags;
        let clear = if tags.matches(Tags::HEAVY_CHARIOT) {1} else if tags.matches(Tags::LIGHT_CHARIOT) {2} else {0};
        if clear > 0 {
            unit.modifiers.push(crate::ModifierDef {
                target: crate::TargetKind::Unit, channel: crate::Channel::ClearTerrainStartMovement,
                predicate: crate::Predicate::Always, op: crate::ModifierOp::Add(clear),
            });
        }
        if matches!(unit.key.as_str(),"medic"|"supply_convoy") {
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Unit,channel:crate::Channel::HealingAura,
                predicate:crate::Predicate::Always,op:crate::ModifierOp::Add(20),
            });
        }
        if unit.key=="byzantine_dromon" {
            use crate::Predicate::{Any, CombatVsDomain};
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                predicate: Any([Domain::Land, Domain::Sea, Domain::Air].map(CombatVsDomain).into()),
                op:crate::ModifierOp::Add(10),
            });
        }
        if unit.key=="colombian_llanero" {
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Unit,channel:crate::Channel::AdjacentSameUnitStrength,
                predicate:crate::Predicate::Always,op:crate::ModifierOp::Add(2),
            });
        }
        if unit.key=="inca_warakaq" {
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Unit,channel:crate::Channel::ExtraAttacks,
                predicate:crate::Predicate::Always,op:crate::ModifierOp::Add(1),
            });
        }
        if matches!(unit.key.as_str(),"scottish_highlander" | "georgian_khevsureti") {
            use crate::Predicate::{Any, CombatOnHills, CombatInWoods};
            let (predicate,amount) = if unit.key=="scottish_highlander" {
                (Any(vec![CombatOnHills,CombatInWoods]),5)
            } else {
                (CombatOnHills,7)
            };
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                predicate,op:crate::ModifierOp::Add(amount),
            });
        }
        if matches!(unit.key.as_str(),"ethiopian_oromo_cavalry" | "georgian_khevsureti") {
            unit.modifiers.push(crate::ModifierDef::flag(crate::RuleFlag::IgnoreHills,crate::Predicate::Always));
        }
        if unit.key=="vietnamese_voi_chien" {
            unit.modifiers.push(crate::ModifierDef::flag(crate::RuleFlag::MoveAfterAttack, crate::Predicate::Always));
        }
        if unit.key=="mayan_hulche" {
            // XP2 OpponentIsWounded only inspects the defending unit for an attacking owner.
            use crate::Predicate::{All, CombatAttacking, CombatVsWounded};
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                predicate:All(vec![CombatAttacking, CombatVsWounded]),op:crate::ModifierOp::Add(5),
            });
        }
        if unit.key=="zulu_impi" {
            for (channel, percent) in [
                (crate::Channel::ExperiencePercent, 25),
                (crate::Channel::FlankingPercent, 100),
            ] {
                unit.modifiers.push(crate::ModifierDef {
                    target: crate::TargetKind::Unit, channel,
                    predicate: crate::Predicate::Always, op: channel.scalar(percent),
                });
            }
        }
        if unit.key=="mali_mandekalu_cavalry" {
            let channel = crate::Channel::KillGoldPercent;
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Unit,channel,
                predicate:crate::Predicate::Always,op:channel.scalar(100),
            });
        }
        {
            use crate::{Channel::*, ModifierDef, Predicate::*, RuleFlag::*, TargetKind};
            let combat = |p, n| ModifierDef::new(TargetKind::Combat, CombatStrength, p, crate::ModifierOp::Add(n));
            let stat = |ch: crate::Channel, n| ModifierDef::new(TargetKind::Unit, ch, Always, ch.scalar(n));
            let flag = |f| ModifierDef::flag(f, Always);
            let rows = &mut unit.modifiers;
            match unit.kind {
                UnitKind::JapaneseSamurai => rows.push(flag(IgnoreWounds)),
                UnitKind::ArabianMamluk => rows.push(flag(HealAfterAction)),
                UnitKind::GreekHoplite => rows.push(combat(AdjacentFriendlyHoplite, 10)),
                UnitKind::SpanishConquistador => rows.push(combat(NearFriendlyReligiousUnit, 10)),
                UnitKind::RussianCossack => rows.extend([combat(CombatInOrUnitAdjacentToOwned, 5), flag(MoveAfterAttack)]),
                UnitKind::FrenchGardeImperiale => rows.extend([combat(HomeContinent, 10), stat(GeneralPointsOnKill, 10)]),
                UnitKind::AmericanRoughRider => rows.push(combat(CombatOnHills, 10)),
                UnitKind::AmericanP51 => rows.extend([combat(CombatVsUnitClass(crate::UnitClass::AirFighter), 5), stat(ExperiencePercent, 50)]),
                UnitKind::GermanUboat => rows.push(combat(CombatOnOcean, 10)),
                UnitKind::DeZevenProvincien => rows.push(combat(CombatVsCityOrDistrict, 7)),
                UnitKind::MapucheMalonRaider => rows.push(combat(CombatNearFriendlyTerritory(4), 5)),
                UnitKind::CanadaMountie => rows.extend([combat(NearPark, 5), combat(NearOwnedPark, 5)]),
                UnitKind::KongoShieldBearer => rows.extend([flag(SeeThroughFeatures),
                    combat(All(vec![CombatDefending, CombatMethod(crate::AttackMode::Ranged)]), 10)]),
                UnitKind::Helicopter => rows.push(flag(IgnoresTerrainCost)),
                UnitKind::EnglishRedcoat => rows.extend([flag(IgnoreShores), combat(Not(Box::new(HomeContinent)), 10)]),
                _ => {}
            }
        }
        unit.combat_capture = match unit.key.as_str() {
            "aztec_eagle_warrior" => Some(crate::CombatCapture::Replace(builder)),
            "english_seadog" => Some(crate::CombatCapture::Original),
            _ => None,
        };
        // All ranged cavalry share ABILITY_IGNORE_ZOC, including the Keshig.
        if tags.matches(Tags::RANGED_CAVALRY.or(Tags::NAVAL_RAIDER)) {
            unit.flags.ignores_zoc = true;
        }
        if unit.key == "norwegian_berserker" {
            use crate::{AttackMode, Channel::*, ModifierDef, ModifierOp::Add, Predicate::*, TargetKind};
            for (predicate, amount) in [
                (CombatAttacking, 10),
                (All(vec![CombatDefending, CombatMethod(AttackMode::Melee)]), -5),
            ] {
                unit.modifiers.push(ModifierDef {
                    target: TargetKind::Combat, channel: CombatStrength, predicate, op: Add(amount),
                });
            }
            unit.modifiers.push(ModifierDef {
                target: TargetKind::Unit, channel: MovementAllowance, predicate: AtWarWithPlotOwner, op: Add(2),
            });
        }
        if unit.key=="gaul_gaesatae" {
            use crate::Predicate::{CombatVsStrongerUnit, CombatVsCityOrDistrict};
            for (predicate,amount) in [(CombatVsStrongerUnit,10),(CombatVsCityOrDistrict,5)] {
                unit.modifiers.push(crate::ModifierDef {
                    target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                    predicate,op:crate::ModifierOp::Add(amount),
                });
            }
        }
        if unit.key=="macedonian_hypaspist" {
            use crate::Predicate::*;
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                predicate:All(vec![CombatAttacking,CombatVsCityOrDistrict]),op:crate::ModifierOp::Add(5),
            });
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Unit,channel:crate::Channel::SupportPercent,
                predicate:Always,op:crate::Channel::SupportPercent.scalar(50),
            });
        }
        if unit.key=="babylonian_sabum_kibittum" {
            use crate::Predicate::*;
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                predicate:Any(vec![CombatVsUnitClass(crate::UnitClass::HeavyCavalry),CombatVsUnitClass(crate::UnitClass::LightCavalry)]),op:crate::ModifierOp::Add(17),
            });
        }
        if unit.key=="macedonian_hetairoi" {
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                predicate:crate::Predicate::NearbyFriendlyUnit(general),op:crate::ModifierOp::Add(5),
            });
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Unit,channel:crate::Channel::GeneralPointsOnKill,
                predicate:crate::Predicate::Always,op:crate::ModifierOp::Add(5),
            });
        }
        if unit.key=="inquisitor" {
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Unit,channel:crate::Channel::TheologicalStrength,
                predicate:crate::Predicate::FriendlyTerritory,op:crate::ModifierOp::Add(35),
            });
        }
        if unit.key=="digger" {
            use crate::Predicate::{NearCoast,CombatOutsideOwnTerritory};
            for (predicate,n) in [(NearCoast,10),(CombatOutsideOwnTerritory,5)]{
                unit.modifiers.push(crate::ModifierDef {
                    target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                    predicate,op:crate::ModifierOp::Add(n),
                });
            }
        }
        if matches!(unit.key.as_str(),"indonesian_jong"|"mongolian_keshig") {
            unit.modifiers.push(crate::ModifierDef::flag(crate::RuleFlag::EscortMobility,crate::Predicate::Always));
        }
        if unit.key=="indonesian_jong" {
            unit.modifiers.push(crate::ModifierDef {
                target:crate::TargetKind::Combat,channel:crate::Channel::CombatStrength,
                predicate:crate::Predicate::InEscort,op:crate::ModifierOp::Add(5)
            });
        }
        if unit.class == UnitClass::NavalRaider {
            unit.modifiers.push(crate::ModifierDef::flag(crate::RuleFlag::ConductCoastalRaid,crate::Predicate::Always));
        }
        if unit.key == "ottoman_barbary_corsair" {
            unit.modifiers.push(crate::ModifierDef::flag(crate::RuleFlag::AdvancedCoastalRaid,crate::Predicate::Always));
        }
    }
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
        let r = stock_rules();
        assert_eq!(r.units.len(), 144);
        use c6_core::{ResourceKind, UnitKind};
        assert_eq!(
            r.unit(UnitKind::CreeOkihtcitaw).upgrade_to,
            Some(UnitKind::Skirmisher)
        );
        for (kind, resource) in [
            (UnitKind::DeZevenProvincien, ResourceKind::Niter),
            (UnitKind::GeorgianKhevsureti, ResourceKind::Iron),
        ] {
            let u = r.unit(kind);
            assert_eq!((u.prereq_resource, u.resource_cost), (Some(resource), 10));
        }
        assert_eq!(r.unit(UnitKind::AmericanRoughRider).collection_index, 65);
        assert_eq!(r.unit(UnitKind::Ranger).collection_index, 66);
        assert!(r.unit(c6_core::UnitKind::SiegeTower).flags.siege_tower);
        assert!(r.unit(c6_core::UnitKind::BatteringRam).flags.ram);
        for (i, unit) in r.units.iter().enumerate() {
            assert_eq!(i, unit.kind.index());
            assert!(
                !r.units[..i]
                    .iter()
                    .any(|d| d.collection_index == unit.collection_index)
            );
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
