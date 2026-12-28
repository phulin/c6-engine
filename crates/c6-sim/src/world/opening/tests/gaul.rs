//! GOTM 227, human Ambiorix on Deity. Exercise the seat and unit rules
//! on the existing flat fixture without generating a map.
use super::*;
use crate::SimRuntime;
use crate::combat::{CombatTarget, evaluate_unit_strength};
use c6_rules::AttackMode;
use c6_state::ProductionItem;

fn opening() -> GameState {
    let (r, ids) = stock_rules();
    let mut state = field(GameSpeed::Standard);
    participants(
        r,
        ids,
        &mut state.world_mut(&mut DeltaLog::new()),
        StockSetup {
            leaders: &[Leader::Ambiorix],
            difficulty: Deity,
            seats: &[SeatDifficulty {
                human: true,
                difficulty: None,
            }; 2],
            ..Default::default()
        },
        2,
        &[],
        &[at(3, 4), at(9, 4)],
    );
    state
}

#[test]
fn gaesatae_replace_the_guard_and_train_before_iron_working() {
    let (r, ids) = stock_rules();
    let mut state = opening();
    let p = state.players().get(A).unwrap();
    assert_eq!(p.units.len(), 2);
    let settler = p.units[0];
    let kind = state.units().get(p.units[1]).unwrap().kind;
    let def = r.unit(kind);
    assert_eq!(def.key, "gaul_gaesatae");
    assert_eq!(
        (def.cost, def.melee, def.base_movement, def.sight),
        (60, 20, 2, 2)
    );
    assert_eq!(r.unit(def.upgrade_to.unwrap()).key, "man_at_arms");
    assert_eq!(r.tech(def.obsolete_tech.unwrap()).key, "replaceable_parts");
    assert!(!construction::trainable_unit_type(
        r,
        state.players().get(PlayerId::new(1)).unwrap(),
        kind
    ));
    let city = apply_found_city(
        r,
        ids,
        &mut state.world_mut(&mut DeltaLog::new()),
        A,
        settler,
        at(3, 4),
        "Aduatuca".into(),
    );
    assert!(construction::can_produce(r, &state, city, ProductionItem::Unit(kind)).is_ok());
    assert!(construction::can_produce(r, &state, city, ProductionItem::Unit(ids.warrior)).is_err());
}

#[test]
fn gaesatae_compare_base_melee_on_either_side_and_separately_fight_districts() {
    let (r, ids) = stock_rules();
    let mut state = opening();
    let b = PlayerId::new(1);
    let settler = state.players().get(b).unwrap().units[0];
    let guard = state.players().get(A).unwrap().units[1];
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let city = apply_found_city(r, ids, &mut w, b, settler, at(9, 4), "Target".into());
    let warrior = spawn_unit(r, &mut w, b, ids.warrior, at(1, 4), None);
    w.edit_unit(warrior, |u| u.formation = c6_rules::MilitaryFormation::Army);
    let archer = spawn_unit(r, &mut w, b, ids.archer, at(1, 3), None);
    let sword = spawn_unit(r, &mut w, b, ids.swordsman, at(1, 5), None);
    let rt = SimRuntime::rebuild(&state);
    for attacking in [true, false] {
        for (target, plot, mode, bonus) in [
            (CombatTarget::Unit(warrior), at(1, 4), AttackMode::Melee, 0),
            (CombatTarget::Unit(sword), at(1, 5), AttackMode::Melee, 10),
            (
                CombatTarget::Unit(archer),
                at(1, 3),
                if attacking {
                    AttackMode::Melee
                } else {
                    AttackMode::Ranged
                },
                0,
            ),
            (
                CombatTarget::City(city),
                at(9, 4),
                if attacking {
                    AttackMode::Melee
                } else {
                    AttackMode::Ranged
                },
                5,
            ),
        ] {
            let home = state.units().get(guard).unwrap().plot;
            let (from, to) = if attacking {
                (home, plot)
            } else {
                (plot, home)
            };
            let strength = |opponent| {
                evaluate_unit_strength(r, &state, &rt, guard, attacking, mode, opponent, from, to)
            };
            assert_eq!(
                strength(Some(target)) - strength(None),
                bonus,
                "{target:?} attacking={attacking}"
            );
        }
    }
}

/// Set C6_GOTM_JSON to scripts/gotm/extract.py output for 786068 → 789666.
#[test]
#[ignore = "requires the extracted GOTM 227 save pair"]
fn gotm_227_gaul_unit_history() {
    let pair: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_AMBIORIX");
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    let (r, ids) = stock_rules();
    let state = opening();
    let p = state.players().get(A).unwrap();
    let mut roster = serde_json::Map::new();
    for &id in &p.units {
        let def = r.unit(state.units().get(id).unwrap().kind);
        let key = format!("UNIT_{}", def.key.to_ascii_uppercase());
        let count = roster.entry(key).or_insert(0.into());
        *count = (count.as_u64().unwrap() + 1).into();
    }
    assert_eq!(
        &roster,
        pair["opening_totals"]["UnitsTrainedByType"]
            .as_object()
            .unwrap()
    );
    let totals = pair["totals"]["UnitsTrainedByType"].as_object().unwrap();
    let replacement = r.leader(p.leader).unwrap().unit(ids.warrior);
    let key = format!("UNIT_{}", r.unit(replacement).key.to_ascii_uppercase());
    assert_eq!(totals[&key], 11);
    assert!(construction::trainable_unit_type(r, p, replacement));
    assert!(!totals.contains_key("UNIT_WARRIOR"));
    println!("Opening {roster:?}, final {key} total {}", totals[&key]);
}
