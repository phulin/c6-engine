//! Class-specific promotion trees. Preserve the four original indices.
use crate::*;
use c6_core::PromotionKind;

pub(super) fn populate(r: &mut Ruleset) {
    use UnitClass::*;
    let mut edges = Vec::new();
    let mut add = |key: &str, unit_class, tier, parents: &'static [&'static str]| {
        let kind = PromotionKind::new(r.promotions.len() as u16);
        let name = key
            .split('_')
            .map(|part| {
                let mut word = part.to_string();
                word[..1].make_ascii_uppercase();
                word
            })
            .collect::<Vec<_>>()
            .join(" ");
        r.promotions.push(PromotionDef {
            concert: ConcertEffect::stock(key),
            spy: SpyEffect::stock(key),
            kind,
            key: key.into(),
            name,
            unit_class,
            tier,
            parents: Vec::new(),
            modifiers: effects(key),
        });
        edges.push(parents);
    };
    add("battlecry", Melee, 1, &[]);
    add("tortoise", Melee, 1, &[]);
    add("volley", Ranged, 1, &[]);
    add("garrison", Ranged, 1, &[]);
    add("ranger", Recon, 1, &[]);
    add("alpine", Recon, 1, &[]);
    add("sentry", Recon, 2, &["ranger", "alpine"]);
    add("guerrilla", Recon, 2, &["ranger", "alpine"]);
    add("spyglass", Recon, 3, &["sentry"]);
    add("ambush", Recon, 3, &["guerrilla"]);
    add("camouflage", Recon, 4, &["spyglass", "ambush"]);
    add("commando", Melee, 2, &["battlecry", "amphibious"]);
    add("amphibious", Melee, 2, &["tortoise", "commando"]);
    add("zweihander", Melee, 3, &["commando", "amphibious"]);
    add("urban_warfare", Melee, 3, &["commando", "amphibious"]);
    add("elite_guard", Melee, 4, &["zweihander", "urban_warfare"]);
    add("arrow_storm", Ranged, 2, &["volley"]);
    add("incendiaries", Ranged, 2, &["garrison"]);
    add("suppression", Ranged, 3, &["incendiaries", "arrow_storm"]);
    add("emplacement", Ranged, 3, &["incendiaries", "arrow_storm"]);
    add(
        "expert_marksman",
        Ranged,
        4,
        &["suppression", "emplacement"],
    );
    add("grape_shot", Siege, 1, &[]);
    add("crew_weapons", Siege, 1, &[]);
    add("shrapnel", Siege, 2, &["grape_shot"]);
    add("shells", Siege, 2, &["crew_weapons"]);
    add("advanced_rangefinding", Siege, 3, &["shrapnel", "shells"]);
    add("expert_crew", Siege, 3, &["shrapnel", "shells"]);
    add(
        "forward_observers",
        Siege,
        4,
        &["advanced_rangefinding", "expert_crew"],
    );
    add("echelon", AntiCavalry, 1, &[]);
    add("thrust", AntiCavalry, 1, &[]);
    add("square", AntiCavalry, 2, &["echelon"]);
    add("schiltron", AntiCavalry, 2, &["thrust"]);
    add("redeploy", AntiCavalry, 3, &["square", "schiltron"]);
    add("choke_points", AntiCavalry, 3, &["square", "schiltron"]);
    add(
        "hold_the_line",
        AntiCavalry,
        4,
        &["redeploy", "choke_points"],
    );
    add("caparison", LightCavalry, 1, &[]);
    add("coursers", LightCavalry, 1, &[]);
    add("depredation", LightCavalry, 2, &["caparison"]);
    add("double_envelopment", LightCavalry, 2, &["coursers"]);
    add(
        "spiking_the_guns",
        LightCavalry,
        3,
        &["depredation", "double_envelopment"],
    );
    add(
        "pursuit",
        LightCavalry,
        3,
        &["depredation", "double_envelopment"],
    );
    add(
        "escort_mobility",
        LightCavalry,
        4,
        &["spiking_the_guns", "pursuit"],
    );
    add("charge", HeavyCavalry, 1, &[]);
    add("barding", HeavyCavalry, 1, &[]);
    add("marauding", HeavyCavalry, 2, &["charge", "rout"]);
    add("rout", HeavyCavalry, 2, &["barding", "marauding"]);
    add("armor_piercing", HeavyCavalry, 3, &["marauding"]);
    add("reactive_armor", HeavyCavalry, 3, &["rout"]);
    add(
        "breakthrough",
        HeavyCavalry,
        4,
        &["armor_piercing", "reactive_armor"],
    );
    add("dogfighting", AirFighter, 1, &[]);
    add("cockpit_armor", AirFighter, 1, &[]);
    add("interceptor", AirFighter, 2, &["dogfighting"]);
    add("strafe", AirFighter, 2, &["cockpit_armor"]);
    add("ground_crews", AirFighter, 3, &["interceptor"]);
    add("tank_buster", AirFighter, 3, &["strafe"]);
    add(
        "drop_tanks",
        AirFighter,
        4,
        &["ground_crews", "tank_buster"],
    );
    add("box_formation", AirBomber, 1, &[]);
    add("evasive_maneuvers", AirBomber, 1, &[]);
    add(
        "torpedo_bomber",
        AirBomber,
        2,
        &["box_formation", "evasive_maneuvers"],
    );
    add(
        "close_air_support",
        AirBomber,
        2,
        &["evasive_maneuvers", "box_formation"],
    );
    add("tactical_maintenance", AirBomber, 3, &["torpedo_bomber"]);
    add("long_range", AirBomber, 3, &["close_air_support"]);
    add(
        "superfortress",
        AirBomber,
        4,
        &["tactical_maintenance", "long_range"],
    );
    add("embolon", NavalMelee, 1, &[]);
    add("helmsman", NavalMelee, 1, &[]);
    add("reinforced_hull", NavalMelee, 2, &["embolon"]);
    add("rutter", NavalMelee, 2, &["helmsman"]);
    add(
        "auxiliary_ships",
        NavalMelee,
        3,
        &["reinforced_hull", "rutter"],
    );
    add("convoy", NavalMelee, 3, &["reinforced_hull", "rutter"]);
    add(
        "creeping_attack",
        NavalMelee,
        4,
        &["auxiliary_ships", "convoy"],
    );
    add("line_of_battle", NavalRanged, 1, &[]);
    add("bombardment", NavalRanged, 1, &[]);
    add("preparatory_fire", NavalRanged, 2, &["line_of_battle"]);
    add("rolling_barrage", NavalRanged, 2, &["bombardment"]);
    add(
        "supply_fleet",
        NavalRanged,
        3,
        &["preparatory_fire", "rolling_barrage"],
    );
    add(
        "proximity_fuses",
        NavalRanged,
        3,
        &["preparatory_fire", "rolling_barrage"],
    );
    add(
        "coincidence_rangefinding",
        NavalRanged,
        4,
        &["supply_fleet", "proximity_fuses"],
    );
    add("flight_deck", NavalCarrier, 1, &[]);
    add("hangar_deck", NavalCarrier, 2, &["flight_deck"]);
    add("folding_wings", NavalCarrier, 3, &["hangar_deck"]);
    add("scout_planes", NavalCarrier, 1, &[]);
    add(
        "advanced_engines",
        NavalCarrier,
        2,
        &["scout_planes", "hangar_deck"],
    );
    add(
        "deck_crews",
        NavalCarrier,
        3,
        &["advanced_engines", "folding_wings"],
    );
    add(
        "super_carrier",
        NavalCarrier,
        4,
        &["folding_wings", "deck_crews"],
    );
    add("loot", NavalRaider, 1, &[]);
    add("boarding", NavalRaider, 1, &[]);
    add("swift_keel", NavalRaider, 2, &["loot", "homing_torpedoes"]);
    add(
        "homing_torpedoes",
        NavalRaider,
        2,
        &["boarding", "swift_keel"],
    );
    add("observation", NavalRaider, 3, &["swift_keel"]);
    add("silent_running", NavalRaider, 3, &["homing_torpedoes"]);
    add(
        "wolfpack",
        NavalRaider,
        4,
        &["observation", "silent_running"],
    );
    add("orator", Apostle, 1, &[]);
    add("proselytizer", Apostle, 1, &[]);
    add("translator", Apostle, 1, &[]);
    add("pilgrim", Apostle, 1, &[]);
    add("indulgence_vendor", Apostle, 1, &[]);
    add("heathen_conversion", Apostle, 1, &[]);
    add("debater", Apostle, 1, &[]);
    add("martyr", Apostle, 1, &[]);
    add("chaplain", Apostle, 1, &[]);
    add("monk_shadow_strike", Monk, 1, &[]);
    add("monk_twilight_veil", Monk, 1, &[]);
    add(
        "monk_exploding_palms",
        Monk,
        2,
        &["monk_shadow_strike", "monk_twilight_veil"],
    );
    add(
        "monk_disciples",
        Monk,
        2,
        &["monk_shadow_strike", "monk_twilight_veil"],
    );
    add(
        "monk_sweeping_wind",
        Monk,
        3,
        &["monk_exploding_palms", "monk_disciples"],
    );
    add(
        "monk_dancing_crane",
        Monk,
        3,
        &["monk_exploding_palms", "monk_disciples"],
    );
    add(
        "monk_cobra_strike",
        Monk,
        4,
        &["monk_sweeping_wind", "monk_dancing_crane"],
    );
    add("spy_technologist", Spy, 1, &[]);
    add("spy_cat_burglar", Spy, 1, &[]);
    add("spy_demolitions", Spy, 1, &[]);
    add("spy_con_artist", Spy, 1, &[]);
    add("spy_guerilla_leader", Spy, 1, &[]);
    add("spy_rocket_scientist", Spy, 1, &[]);
    add("spy_seduction", Spy, 1, &[]);
    add("spy_disguise", Spy, 1, &[]);
    add("spy_linguist", Spy, 1, &[]);
    add("spy_quartermaster", Spy, 1, &[]);
    add("spy_ace_driver", Spy, 1, &[]);
    add("spy_smear_campaign", Spy, 1, &[]);
    add("spy_covert_action", Spy, 1, &[]);
    add("spy_license_to_kill", Spy, 1, &[]);
    add("album_cover_art", RockBand, 1, &[]);
    add("arena_rock", RockBand, 1, &[]);
    add("glam_rock", RockBand, 1, &[]);
    add("goes_to", RockBand, 1, &[]);
    add("indie", RockBand, 1, &[]);
    add("music_festival", RockBand, 1, &[]);
    add("pop", RockBand, 1, &[]);
    add("reggae_rock", RockBand, 1, &[]);
    add("religious_rock", RockBand, 1, &[]);
    add("roadies", RockBand, 1, &[]);
    add("space_rock", RockBand, 1, &[]);
    add("surf_rock", RockBand, 1, &[]);
    add("spy_satchel_charges", Spy, 1, &[]);
    add("spy_surveillance", Spy, 1, &[]);
    add("spy_polygraph", Spy, 1, &[]);
    add("gdr_aa_defense", GiantDeathRobot, 1, &[]);
    add("gdr_siege_laser", GiantDeathRobot, 1, &[]);
    add("gdr_bonus_movement", GiantDeathRobot, 1, &[]);
    add("gdr_armor_upgrade", GiantDeathRobot, 1, &[]);
    add("nihang_flanked_bonus", Nihang, 1, &[]);
    add("nihang_faith_for_victories", Nihang, 1, &[]);
    add(
        "nihang_movement_bonus",
        Nihang,
        2,
        &["nihang_flanked_bonus", "nihang_no_wounded_penalty"],
    );
    add(
        "nihang_no_wounded_penalty",
        Nihang,
        2,
        &["nihang_faith_for_victories", "nihang_movement_bonus"],
    );
    add(
        "nihang_suzerain_combat_bonus",
        Nihang,
        3,
        &["nihang_movement_bonus", "nihang_no_wounded_penalty"],
    );
    for (tech, promo) in [
        ("advanced_ai", "gdr_aa_defense"),
        ("advanced_power_cells", "gdr_siege_laser"),
        ("cybernetics", "gdr_bonus_movement"),
        ("smart_materials", "gdr_armor_upgrade"),
    ] {
        let kind = r.promotions.iter().find(|p| p.key == promo).unwrap().kind;
        r.techs
            .iter_mut()
            .find(|t| t.key == tech)
            .unwrap()
            .grants_promotion = Some(kind);
    }

    for (i, parents) in edges.into_iter().enumerate() {
        r.promotions[i].parents = parents
            .iter()
            .map(|&key| {
                r.promotions
                    .iter()
                    .find(|p| p.key == key)
                    .expect("promotion parent")
                    .kind
            })
            .collect();
    }
}

fn effects(key: &str) -> Vec<ModifierDef> {
    use crate::UnitClass as Class;
    use Channel::*;
    use Predicate::*;
    use RuleFlag::*;
    let bonus = |predicate, n| ModifierDef {
        target: TargetKind::Combat,
        channel: CombatStrength,
        predicate,
        op: ModifierOp::Add(n),
    };
    let stat = |channel, n| ModifierDef {
        target: TargetKind::Unit,
        channel,
        predicate: Always,
        op: channel.scalar(n),
    };
    let flag = |f| ModifierDef::flag(f, Always);
    let defending = |mode| All(vec![CombatDefending, CombatMethod(mode)]);
    let versus = |classes: &[Class]| Any(classes.iter().copied().map(CombatVsUnitClass).collect());
    let land = || CombatVsDomain(Domain::Land);
    let sea = || CombatVsDomain(Domain::Sea);
    let attacking = |predicate| All(vec![CombatAttacking, predicate]);
    let against_defenses = |strength| bonus(attacking(DefenderOnDefensibleDistrict), strength);
    match key {
        "escort_mobility" => vec![flag(EscortMobility)],
        "convoy" => vec![bonus(InEscort, 10)],
        "battlecry" => vec![bonus(
            attacking(versus(&[Class::Melee, Class::Ranged, Class::AntiCavalry])),
            7,
        )],
        "barding" => vec![bonus(defending(AttackMode::Ranged), 7)],
        "tortoise" => vec![bonus(defending(AttackMode::Ranged), 10)],
        "volley" => vec![bonus(All(vec![CombatAttacking, land()]), 5)],
        "garrison" => vec![bonus(
            Any(vec![CombatOnDistrictOrCity, AttackerOnDefensiveImprovement]),
            10,
        )],
        "depredation" | "superfortress" => vec![flag(AdvancedPillaging)],
        "loot" => vec![flag(ConductCoastalRaid), stat(RaidGold, 50)],
        "camouflage" | "monk_twilight_veil" => vec![flag(Concealed)],
        "ranger" => vec![flag(IgnoreWoods)],
        "alpine" => vec![flag(IgnoreHills)],
        "sentry" => vec![flag(SeeThroughFeatures)],
        "guerrilla" | "silent_running" => vec![flag(MoveAfterAttack)],
        "spyglass" | "rutter" | "observation" | "scout_planes" => vec![stat(SightRange, 1)],
        "ambush" => vec![bonus(Always, 20)],
        "commando" => vec![stat(MovementAllowance, 1), flag(ScaleCliffs)],
        "redeploy" | "helmsman" | "swift_keel" | "advanced_engines" => {
            vec![stat(MovementAllowance, 1)]
        }
        "amphibious" => vec![flag(IgnoresRiverPenalty), flag(IgnoreShores)],
        "zweihander" => vec![bonus(CombatVsUnitClass(Class::AntiCavalry), 7)],
        "urban_warfare" => vec![bonus(
            All(vec![CombatMethod(AttackMode::Melee), DefenderOnDistrict]),
            10,
        )],
        "elite_guard" | "breakthrough" | "monk_sweeping_wind" => {
            vec![stat(ExtraAttacks, 1), flag(MoveAfterAttack)]
        }
        "arrow_storm" => vec![bonus(
            attacking(Not(Box::new(CombatVsDomain(Domain::Air)))),
            7,
        )],
        "incendiaries" | "bombardment" => vec![against_defenses(7)],
        "suppression" => vec![flag(ExertZoneOfControl)],
        // XP2's all-of set queries the city center district type on the
        // proposed combat itself. It exposes no IDistrictInterface, so
        // DistrictTypeMatches is never met, even on a city strike.
        "emplacement" => Vec::new(),
        "expert_marksman" | "wolfpack" => vec![stat(ExtraAttacks, 1)],
        "grape_shot" => vec![bonus(land(), 7)],
        "crew_weapons" => vec![bonus(CombatDefending, 7)],
        "shrapnel" => vec![bonus(land(), 10)],
        "shells" => vec![bonus(CombatVsCityOrDistrict, 10)],
        "advanced_rangefinding" => vec![bonus(All(vec![CombatAttacking, sea()]), 10)],
        "expert_crew" => vec![flag(AttackAfterMoving)],
        "forward_observers" | "coincidence_rangefinding" => vec![stat(AttackRange, 1)],
        "echelon" => vec![bonus(
            versus(&[Class::LightCavalry, Class::HeavyCavalry]),
            5,
        )],
        "thrust" => vec![bonus(CombatVsUnitClass(Class::Melee), 5)],
        "schiltron" => vec![bonus(
            All(vec![CombatDefending, CombatVsUnitClass(Class::Melee)]),
            10,
        )],
        "choke_points" => vec![bonus(All(vec![CombatDefending, CombatOnRoughTerrain]), 7)],
        "caparison" => vec![bonus(CombatVsUnitClass(Class::AntiCavalry), 5)],
        "coursers" => vec![bonus(attacking(versus(&[Class::Ranged, Class::Siege])), 5)],
        "spiking_the_guns" => vec![bonus(attacking(CombatVsUnitClass(Class::Siege)), 7)],
        "roadies" => vec![stat(MovementAllowance, 4)],
        "pursuit" => vec![stat(MovementAllowance, 1)],
        "charge" => vec![bonus(All(vec![CombatAttacking, CombatVsFortified]), 10)],
        "marauding" => vec![bonus(attacking(DefenderOnDistrict), 7)],
        "rout" => vec![bonus(attacking(CombatVsWounded), 5)],
        "square" => vec![stat(SupportPercent, 100)],
        "double_envelopment" | "monk_shadow_strike" => vec![stat(FlankingPercent, 100)],
        "hold_the_line" => vec![stat(AdjacentAntiCavalry, 10)],
        "reactive_armor" => vec![bonus(
            All(vec![
                CombatDefending,
                versus(&[Class::AntiCavalry, Class::HeavyCavalry]),
            ]),
            7,
        )],
        "armor_piercing" => vec![bonus(CombatVsUnitClass(Class::HeavyCavalry), 7)],
        "embolon" => vec![bonus(sea(), 7)],
        "creeping_attack" => vec![bonus(CombatVsUnitClass(Class::NavalRaider), 14)],
        "homing_torpedoes" => vec![bonus(sea(), 10)],
        "boarding" => vec![stat(NavalKillGoldPercent, 100)],
        "proximity_fuses" => vec![bonus(
            All(vec![CombatDefending, CombatVsDomain(Domain::Air)]),
            7,
        )],
        "ground_crews" | "tactical_maintenance" | "deck_crews" => vec![flag(HealAfterAction)],
        "auxiliary_ships" | "supply_fleet" | "super_carrier" => {
            vec![stat(EnemyHealing, 5), stat(NeutralHealing, 10)]
        }
        "reinforced_hull" => vec![bonus(defending(AttackMode::Ranged), 10)],
        "line_of_battle" => vec![bonus(All(vec![CombatAttacking, sea()]), 7)],
        "rolling_barrage" => vec![against_defenses(10)],
        "preparatory_fire" => vec![bonus(attacking(land()), 7)],
        "flight_deck" | "hangar_deck" | "folding_wings" => vec![stat(AirSlots, 1)],
        "dogfighting" | "box_formation" => vec![bonus(CombatVsUnitClass(Class::AirFighter), 7)],
        "interceptor" => vec![bonus(CombatVsUnitClass(Class::AirBomber), 7)],
        "cockpit_armor" | "evasive_maneuvers" => vec![bonus(CombatVsAntiAir, 7)],
        "torpedo_bomber" => vec![bonus(All(vec![CombatAttacking, sea()]), 17)],
        "close_air_support" => vec![bonus(All(vec![CombatAttacking, land()]), 12)],
        "strafe" | "tank_buster" => {
            let cavalry = versus(&[Class::LightCavalry, Class::HeavyCavalry]);
            let opponent = if key == "strafe" {
                All(vec![
                    Not(Box::new(CombatVsDomain(Domain::Air))),
                    Not(Box::new(cavalry)),
                ])
            } else {
                cavalry
            };
            vec![bonus(All(vec![CombatAttacking, opponent]), 17)]
        }
        "long_range" | "drop_tanks" => vec![stat(AttackRange, 2)],
        "gdr_aa_defense" => vec![stat(AntiAirStrength, 40)],
        "gdr_armor_upgrade" => vec![bonus(
            All(vec![
                CombatDefending,
                Not(Box::new(CombatVsDomain(Domain::Air))),
            ]),
            10,
        )],
        "gdr_siege_laser" => vec![
            flag(IgnoreRangedDistrictPenalty),
            bonus(CombatVsCityOrDistrict, 30),
        ],
        "gdr_bonus_movement" => vec![stat(MovementAllowance, 3), stat(JumpRange, 5)],
        "debater" => vec![stat(TheologicalStrength, 20)],
        "martyr" => vec![flag(Martyr)],
        // Added to the unit's innate 25% expulsion.
        "proselytizer" => vec![stat(PressureRemoval, 50)],
        "pilgrim" => vec![stat(DeferredSpreadCharges, 3)],
        "heathen_conversion" => vec![flag(ConvertBarbarians)],
        "chaplain" => vec![stat(HealingAura, 20)],
        "indulgence_vendor" => vec![stat(ConversionGold, 100)],
        "translator" => vec![stat(SpreadStrength, 200)],
        "orator" => vec![stat(SpreadCharges, 2)],
        "nihang_flanked_bonus" => vec![bonus(UnitFlanked, 7)],
        "nihang_faith_for_victories" => vec![stat(KillFaithPercent, 50)],
        "nihang_movement_bonus" => vec![stat(MovementAllowance, 1)],
        "nihang_no_wounded_penalty" => vec![stat(WoundPenaltyDiscount, 100)],
        "nihang_suzerain_combat_bonus" => vec![bonus(SuzerainOf(crate::CityState::Lahore), 10)],
        "monk_disciples" => vec![flag(LandVictorySpread)],
        "monk_exploding_palms" => vec![bonus(Always, 10)],
        "monk_cobra_strike" => vec![bonus(Always, 15)],
        "monk_dancing_crane" => vec![stat(MovementAllowance, 1)],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn promotion_edges_are_class_local_and_all_nodes_reachable() {
        let r = crate::stock_rules().0;
        assert_eq!(r.promotions.len(), 145);
        assert_eq!(
            r.promotions.iter().map(|p| p.parents.len()).sum::<usize>(),
            120
        );
        for def in &r.promotions {
            for &parent in &def.parents {
                let p = r.promotion(parent);
                assert_eq!(p.unit_class, def.unit_class);
            }
        }

        // Same-tier edges can be reciprocal. Learning any one parent suffices.
        let mut learned = c6_core::BitMask192::default();
        loop {
            let before = learned;
            for def in &r.promotions {
                if def.parents.is_empty() || def.parents.iter().any(|k| learned.contains(k.index()))
                {
                    learned.insert(def.kind.index());
                }
            }
            if before == learned {
                break;
            }
        }
        assert!(
            r.promotions
                .iter()
                .all(|d| learned.contains(d.kind.index()))
        );
    }
}
