use super::*;
use crate::{
    SimRuntime,
    combat::{CombatTarget, evaluate_unit_strength},
    economy,
    world::{
        barbarians::scenarios::{BARB, CAMP, setup},
        spawn_unit,
    },
};
use c6_rules::{AttackMode, RuleFlag, stock_rules};

#[test]
fn naval_claim_precedes_shipbuilding_but_quadrireme_wins_the_tie() {
    let mut s = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_clan_claim_counter(0);
    let id = w
        .start_tribe(
            CAMP,
            TribeName {
                kind: TribeKind::Clan(ClanKind::Naval),
                number: 4,
            },
        )
        .unwrap();
    let ship = UnitKind::ByzantineDromon;
    let pick = |s: &GameState| best(s, BARB, id, RecruitTag::NavalRanged);
    assert_eq!(pick(w.state()), None);
    w.claim_clan_unit(id, ship);
    assert_eq!(pick(w.state()), Some(ship));
    w.grant_tech(BARB, c6_core::TechKind::Shipbuilding);
    assert_eq!(pick(w.state()), Some(UnitKind::Quadrireme));
}

#[test]
fn foreign_replacements_and_hills() {
    let r = stock_rules();
    let mut s = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(1);
    let oromo = UnitKind::EthiopianOromoCavalry;
    let p = w.state().players().get(a).unwrap();
    assert!(!economy::trainable_unit_type(r, p, oromo));
    w.add_unit_type_unlock(a, oromo);
    let p = w.state().players().get(a).unwrap();
    assert!(!economy::trainable_unit_type(r, p, UnitKind::Courser));
    assert!(economy::trainable_unit_type(r, p, oromo));
    assert_eq!(economy::available_upgrade(r, p, UnitKind::Horseman), None);
    w.grant_tech(a, r.unit(oromo).prereq_tech.unwrap());
    assert_eq!(
        economy::available_upgrade(r, w.state().players().get(a).unwrap(), UnitKind::Horseman),
        Some(oromo)
    );
    let id = spawn_unit(&mut w, a, oromo, PlotId::new(81), None);
    assert!(crate::modifiers::has_ability(
        w.state(),
        w.state().units().get(id).unwrap(),
        RuleFlag::IgnoreHills
    ));
    assert_eq!((r.unit(oromo).resource_cost, r.unit(oromo).sight), (10, 3));
}

#[test]
fn dromon_targets_units_and_llaneros_count_only_owned_neighbors() {
    let r = stock_rules();
    let mut s = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(1);
    let p = PlotId::new;
    for n in [41, 42] {
        w.set_terrain(p(n), Terrain::Coast, false);
    }
    let ship = spawn_unit(&mut w, a, UnitKind::ByzantineDromon, p(41), None);
    let foe = spawn_unit(&mut w, BARB, UnitKind::Galley, p(42), None);
    let horse = spawn_unit(&mut w, a, UnitKind::ColombianLlanero, p(141), None);
    let enemy = spawn_unit(&mut w, BARB, UnitKind::ColombianLlanero, p(142), None);
    spawn_unit(&mut w, a, UnitKind::Cavalry, p(140), None);
    let strength = |s: &GameState, id, mode, target, from, to| {
        evaluate_unit_strength(
            crate::World::from_parts(s, &SimRuntime::rebuild(s)),
            id,
            true,
            mode,
            target,
            p(from),
            p(to),
        )
    };
    let ship_attack = |target| strength(w.state(), ship, AttackMode::Ranged, target, 41, 42);
    assert_eq!(
        ship_attack(Some(CombatTarget::Unit(foe))) - ship_attack(None),
        10
    );
    assert_eq!(r.unit(UnitKind::ByzantineDromon).range, 2);
    let attack = |s: &GameState| {
        strength(
            s,
            horse,
            AttackMode::Melee,
            Some(CombatTarget::Unit(enemy)),
            141,
            142,
        )
    };
    let base = attack(w.state());
    spawn_unit(&mut w, a, UnitKind::ColombianLlanero, p(121), None);
    assert_eq!(attack(w.state()), base + 2);
    spawn_unit(&mut w, a, UnitKind::ColombianLlanero, p(161), None);
    assert_eq!(attack(w.state()), base + 4);
}

#[test]
fn claimed_recon_and_melee_abilities_follow_the_battle_plot() {
    let mut s = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = PlotId::new;
    let warakaq = spawn_unit(&mut w, BARB, UnitKind::IncaWarakaq, p(81), None);
    assert_eq!(
        crate::combat::attacks_per_turn(w.state(), w.state().units().get(warakaq).unwrap()),
        2
    );
    let enemy = spawn_unit(
        &mut w,
        PlayerId::new(1),
        c6_core::UnitKind::Warrior,
        p(142),
        None,
    );
    for (kind, from, mode) in [
        (UnitKind::GeorgianKhevsureti, 141, AttackMode::Melee),
        (UnitKind::ScottishHighlander, 143, AttackMode::Ranged),
    ] {
        w.set_terrain(p(from), Terrain::Grassland, true);
        let id = spawn_unit(&mut w, BARB, kind, p(from), None);
        assert_eq!(
            crate::modifiers::has_ability(
                w.state(),
                w.state().units().get(id).unwrap(),
                RuleFlag::IgnoreHills
            ),
            kind == UnitKind::GeorgianKhevsureti
        );
        let mut base = None;
        for (hill, feature, bonus) in [
            (false, Feature::None, 0),
            (false, Feature::Rainforest, 0),
            (
                false,
                Feature::Woods,
                if kind == UnitKind::GeorgianKhevsureti {
                    0
                } else {
                    5
                },
            ),
            (
                true,
                Feature::None,
                if kind == UnitKind::GeorgianKhevsureti {
                    7
                } else {
                    5
                },
            ),
            (
                true,
                Feature::Woods,
                if kind == UnitKind::GeorgianKhevsureti {
                    7
                } else {
                    5
                },
            ),
        ] {
            w.set_terrain(p(142), Terrain::Grassland, hill);
            w.set_feature(p(142), feature);
            let s = w.state();
            let value = evaluate_unit_strength(
                crate::World::from_parts(s, &SimRuntime::rebuild(s)),
                id,
                true,
                mode,
                Some(CombatTarget::Unit(enemy)),
                p(from),
                p(142),
            );
            assert_eq!(
                value,
                *base.get_or_insert(value) + bonus,
                "{kind:?} {hill} {feature:?}"
            );
        }
    }
}

#[test]
fn claim_strength_includes_unassigned_carriers_and_aircraft() {
    let r = stock_rules();
    let mut techs = r.barbarian_research.free_techs;
    assert!(r.clans.strength_units.contains(&UnitKind::AircraftCarrier));
    // Combined Arms also unlocks the 85-strength Destroyer.
    techs.insert(
        r.unit(UnitKind::AircraftCarrier)
            .prereq_tech
            .unwrap()
            .index(),
    );
    assert_eq!(claim_limits(r, techs, BitMask128::EMPTY), (93, 27));
    let mut techs = r.barbarian_research.free_techs;
    techs.insert(r.unit(UnitKind::Biplane).prereq_tech.unwrap().index());
    assert_eq!(claim_limits(r, techs, BitMask128::EMPTY), (88, 82));
    techs.insert(r.unit(UnitKind::Fighter).prereq_tech.unwrap().index());
    // America’s P-51 cannot increase either limit.
    assert_eq!(claim_limits(r, techs, BitMask128::EMPTY), (110, 110));
}
