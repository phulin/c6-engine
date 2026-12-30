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

fn unit(index: u8) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.collection_index == index)
        .unwrap()
        .kind
}

#[test]
#[ignore = "requires the two GOTM 222 clan ledgers"]
fn gotm_222_clan_claim_roles() {
    let data: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222_CLANS").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut dates = Vec::new();
    let mask = |keys: &serde_json::Value| {
        let mut result = BitMask128::EMPTY;
        for key in keys.as_array().unwrap() {
            let tech = r.techs.iter().find(|t| key == t.collection_index).unwrap();
            result.insert(tech.kind.index());
        }
        result
    };
    let shared = mask(&data[4]);
    assert_eq!(shared.count(), 43);
    for row in data[3].as_array().unwrap() {
        let n = row[0].as_u64().unwrap() as u8;
        let Some(t) = row[1].as_u64() else { continue };
        let name = data[1][t as usize]["name"].as_str().unwrap();
        let clan = match name.rsplit_once('_').unwrap().0 {
            "BARBARIAN_CLAN_MELEE_OPEN" => ClanKind::Open,
            "BARBARIAN_CLAN_MELEE_HILLS" => ClanKind::Hills,
            "BARBARIAN_CLAN_MELEE_FOREST" => ClanKind::Forest,
            "BARBARIAN_CLAN_CAVALRY_OPEN" => ClanKind::PlainsRiders,
            "BARBARIAN_CLAN_NAVAL" => ClanKind::Naval,
            _ => panic!("{name}"),
        };
        let (_, _, tags) = r
            .clans
            .claims
            .iter()
            .find(|(k, _, _)| *k == unit(n))
            .unwrap();
        assert!(
            clan.roles()
                .into_iter()
                .flatten()
                .any(|role| tags.contains(role)),
            "{row}"
        );
        let date = row[2].as_u64().unwrap();
        let era = [48, 88, 128, 168, 208]
            .into_iter()
            .filter(|&start| date >= start)
            .count();
        let u = r.unit(unit(n));
        assert!(u.era as usize <= era, "{row}");
        // The final shared and private lists bound what was possible at
        // the claim date. They cannot date a particular discovery.
        let private = mask(&data[1][t as usize]["stolen"]);
        let (m, d) = claim_limits(r, BitMask128(shared.0 | private.0), BitMask128::EMPTY);
        assert!(u.melee <= m && u.ranged <= d, "{row}");
        dates.push(date);
    }
    dates.sort_unstable();
    assert_eq!(dates.len(), 30);
    assert_eq!(dates[0], 5);
    assert!(dates.windows(2).all(|p| p[1] - p[0] >= 5));
    for boundary in [48, 88, 128, 168, 208] {
        assert!(dates.contains(&boundary));
    }
    assert_eq!(data[1][26]["stolen"], serde_json::json!([53]));
    assert_eq!(data[1][17]["stolen"], serde_json::json!([8, 12]));
    assert_eq!(data[1][0]["stolen"], serde_json::json!([4, 8, 12, 20]));
    assert_eq!(data[3][42], serde_json::json!([137, 10, 53]));
    assert_eq!(data[3][41], serde_json::json!([136, -1, -1]));
    assert_eq!(data[1][10]["name"], "BARBARIAN_CLAN_NAVAL_4");
    assert!(
        !data[3]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v[0] == 141 || v[0] == 138)
    );
}

#[test]
fn naval_claim_precedes_shipbuilding_but_quadrireme_wins_the_tie() {
    let r = stock_rules();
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
    let ship = unit(137);
    let pick = |s: &GameState| best(r, s, BARB, id, RecruitTag::NavalRanged);
    assert_eq!(pick(w.state()), None);
    w.edit_tribe(id, |t| {
        t.clan.as_mut().unwrap().claims.insert(ship.index());
    });
    assert_eq!(pick(w.state()), Some(ship));
    w.player_mut(BARB)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Shipbuilding.index());
    assert_eq!(pick(w.state()), Some(unit(40)));
}

#[test]
fn foreign_replacements_and_hills() {
    let r = stock_rules();
    let mut s = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let a = PlayerId::new(1);
    let oromo = unit(141);
    let p = w.player_mut(a).unwrap();
    assert!(!economy::trainable_unit_type(r, &p, oromo));
    p.unique_units.insert(oromo.index());
    assert!(!economy::trainable_unit_type(r, &p, unit(118)));
    assert!(economy::trainable_unit_type(r, &p, oromo));
    assert_eq!(economy::available_upgrade(r, &p, unit(34)), None);
    p.techs.insert(r.unit(oromo).prereq_tech.unwrap().index());
    assert_eq!(economy::available_upgrade(r, &p, unit(34)), Some(oromo));
    let id = spawn_unit(&mut w, a, oromo, PlotId::new(81), None);
    assert!(crate::modifiers::has_ability(
        r,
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
    let ship = spawn_unit(&mut w, a, unit(137), p(41), None);
    let foe = spawn_unit(&mut w, BARB, unit(26), p(42), None);
    let horse = spawn_unit(&mut w, a, unit(136), p(141), None);
    let enemy = spawn_unit(&mut w, BARB, unit(136), p(142), None);
    spawn_unit(&mut w, a, unit(59), p(140), None);
    let strength = |s: &GameState, id, mode, target, from, to| {
        evaluate_unit_strength(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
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
    assert_eq!(r.unit(unit(137)).range, 2);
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
    spawn_unit(&mut w, a, unit(136), p(121), None);
    assert_eq!(attack(w.state()), base + 2);
    spawn_unit(&mut w, a, unit(136), p(161), None);
    assert_eq!(attack(w.state()), base + 4);
}

#[test]
fn claimed_recon_and_melee_abilities_follow_the_battle_plot() {
    let r = stock_rules();
    let mut s = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = PlotId::new;
    let warakaq = spawn_unit(&mut w, BARB, unit(125), p(81), None);
    assert_eq!(
        crate::combat::attacks_per_turn(r, w.state(), w.state().units().get(warakaq).unwrap()),
        2
    );
    let enemy = spawn_unit(
        &mut w,
        PlayerId::new(1),
        c6_core::UnitKind::Warrior,
        p(142),
        None,
    );
    for (index, from, mode) in [
        (110, 141, AttackMode::Melee),
        (107, 143, AttackMode::Ranged),
    ] {
        w.set_terrain(p(from), Terrain::Grassland, true);
        let id = spawn_unit(&mut w, BARB, unit(index), p(from), None);
        assert_eq!(
            crate::modifiers::has_ability(
                r,
                w.state(),
                w.state().units().get(id).unwrap(),
                RuleFlag::IgnoreHills
            ),
            index == 110
        );
        let mut base = None;
        for (hill, feature, bonus) in [
            (false, Feature::None, 0),
            (false, Feature::Rainforest, 0),
            (false, Feature::Woods, if index == 110 { 0 } else { 5 }),
            (true, Feature::None, if index == 110 { 7 } else { 5 }),
            (true, Feature::Woods, if index == 110 { 7 } else { 5 }),
        ] {
            w.set_terrain(p(142), Terrain::Grassland, hill);
            w.set_feature(p(142), feature);
            let s = w.state();
            let value = evaluate_unit_strength(
                crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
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
                "{index} {hill} {feature:?}"
            );
        }
    }
}

#[test]
fn claim_strength_includes_unassigned_carriers_and_aircraft() {
    let r = stock_rules();
    let mut techs = r.barbarian_research.free_techs;
    assert!(r.clans.strength_units.contains(&unit(81)));
    // Combined Arms also unlocks the 85-strength Destroyer.
    techs.insert(r.unit(unit(81)).prereq_tech.unwrap().index());
    assert_eq!(claim_limits(r, techs, BitMask128::EMPTY), (93, 27));
    let mut techs = r.barbarian_research.free_techs;
    techs.insert(r.unit(unit(67)).prereq_tech.unwrap().index());
    assert_eq!(claim_limits(r, techs, BitMask128::EMPTY), (88, 82));
    techs.insert(r.unit(unit(76)).prereq_tech.unwrap().index());
    // America’s P-51 cannot increase either limit.
    assert_eq!(claim_limits(r, techs, BitMask128::EMPTY), (110, 110));
}
