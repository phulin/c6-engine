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
use c6_state::DeltaLog;

fn unit(index: u8) -> UnitKind {
    stock_rules()
        .0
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
    let r = stock_rules().0;
    let mut claimed = 0;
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
        claimed += 1;
    }
    assert_eq!(claimed, 30);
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
    let (r, i) = stock_rules();
    let mut s = setup();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    w.player_mut(BARB).unwrap().insert_tech(i.shipbuilding);
    assert_eq!(pick(w.state()), Some(unit(40)));
}

#[test]
fn foreign_replacements_and_hills() {
    let (r, _) = stock_rules();
    let mut s = setup();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(1);
    let oromo = unit(141);
    let mut p = w.player_mut(a).unwrap();
    assert!(!economy::trainable_unit_type(r, &p, oromo));
    p.unique_units_mut().insert(oromo.index());
    assert!(!economy::trainable_unit_type(r, &p, unit(118)));
    assert!(economy::trainable_unit_type(r, &p, oromo));
    assert_eq!(economy::available_upgrade(r, &p, unit(34)), None);
    p.insert_tech(r.unit(oromo).prereq_tech.unwrap());
    assert_eq!(economy::available_upgrade(r, &p, unit(34)), Some(oromo));
    let id = spawn_unit(r, &mut w, a, oromo, PlotId::new(81), None);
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
    let (r, _) = stock_rules();
    let mut s = setup();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(1);
    let p = PlotId::new;
    for n in [41, 42] {
        w.set_terrain(p(n), Terrain::Coast, false);
    }
    let ship = spawn_unit(r, &mut w, a, unit(137), p(41), None);
    let foe = spawn_unit(r, &mut w, BARB, unit(26), p(42), None);
    let horse = spawn_unit(r, &mut w, a, unit(136), p(141), None);
    let enemy = spawn_unit(r, &mut w, BARB, unit(136), p(142), None);
    spawn_unit(r, &mut w, a, unit(59), p(140), None);
    let strength = |s: &GameState, id, mode, target, from, to| {
        evaluate_unit_strength(
            r,
            s,
            &SimRuntime::rebuild(s),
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
    spawn_unit(r, &mut w, a, unit(136), p(121), None);
    assert_eq!(attack(w.state()), base + 2);
    spawn_unit(r, &mut w, a, unit(136), p(161), None);
    assert_eq!(attack(w.state()), base + 4);
}
