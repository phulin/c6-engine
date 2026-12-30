//! GOTM 227, human Ambiorix on Deity. Exercise the seat and unit rules
//! on the existing flat fixture without generating a map.
use super::*;
use crate::SimRuntime;
use crate::combat::{CombatTarget, evaluate_unit_strength};
use crate::state::ProductionItem;
use c6_rules::AttackMode;

fn opening() -> GameState {
    opening_at(GameSpeed::Standard)
}
fn opening_at(speed: GameSpeed) -> GameState {
    let (r, ids) = stock_rules();
    let mut state = field(speed);
    participants(
        ids,
        &mut state.world_with_rules(r, &mut crate::SimRuntime::setup()),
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
        ids,
        &mut state.world_with_rules(r, &mut crate::SimRuntime::setup()),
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
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = apply_found_city(ids, &mut w, b, settler, at(9, 4), "Target".into());
    let warrior = spawn_unit(&mut w, b, ids.warrior, at(1, 4), None);
    w.edit_unit(warrior, |u| u.formation = c6_rules::MilitaryFormation::Army);
    let archer = spawn_unit(&mut w, b, ids.archer, at(1, 3), None);
    let sword = spawn_unit(&mut w, b, ids.swordsman, at(1, 5), None);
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
                evaluate_unit_strength(
                    crate::World::from_parts(r, &state, &rt),
                    guard,
                    attacking,
                    mode,
                    opponent,
                    from,
                    to,
                )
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
    let score = crate::lifecycle::live_score(r, &state, A);
    assert_eq!(score.era_score, 4);
    assert_eq!(score.total(), 4);
    for t in 1..=18 {
        assert_eq!(
            pair["graphs"]["ERASCORE"][t - 1],
            serde_json::json!([t, score.era_score as f64])
        );
        if t <= 4 {
            assert_eq!(pair["turns"][t - 1]["score"], score.total());
        }
    }
    let totals = pair["totals"]["UnitsTrainedByType"].as_object().unwrap();
    let replacement = r.leader(p.leader).unwrap().unit(ids.warrior);
    let key = format!("UNIT_{}", r.unit(replacement).key.to_ascii_uppercase());
    assert_eq!(totals[&key], 11);
    assert!(construction::trainable_unit_type(r, p, replacement));
    assert!(!totals.contains_key("UNIT_WARRIOR"));
    // The history includes opening units and Great People. Classify
    // recorded kinds without treating these totals as queue completions.
    let mut noncivilian = 0;
    let mut tagged = 0;
    for (key, n) in totals {
        let kind = r
            .units
            .iter()
            .find(|d| format!("UNIT_{}", d.key.to_ascii_uppercase()) == *key)
            .unwrap();
        if kind.formation != c6_rules::FormationClass::Civilian {
            noncivilian += n.as_u64().unwrap();
        }
        let mut ctx = crate::modifiers::EvalContext::for_player(A);
        ctx.unit.target = Some(kind.kind);
        if crate::modifiers::sum_i32(
            r,
            &state,
            c6_rules::TargetKind::Unit,
            c6_rules::Channel::NeighborCombatStrength,
            &ctx,
        ) == 2
        {
            tagged += n.as_u64().unwrap();
        }
    }
    assert_eq!(
        totals.values().map(|n| n.as_u64().unwrap()).sum::<u64>(),
        182
    );
    assert_eq!((noncivilian, tagged), (43, 23));
    println!("Opening {roster:?}, final {key} total {}", totals[&key]);
}

#[test]
fn neighbor_bonus_counts_both_sides_and_checks_ability_tags() {
    let (r, i) = stock_rules();
    let ranger = r.units.iter().find(|d| d.key == "ranger").unwrap().kind;
    for (kind, mode, bonus) in [
        (
            r.leader(Some(Leader::Ambiorix)).unwrap().unit(i.warrior),
            AttackMode::Melee,
            4,
        ),
        (i.spearman, AttackMode::Melee, 4),
        (i.archer, AttackMode::Ranged, 4),
        (ranger, AttackMode::Ranged, 4),
        (i.scout, AttackMode::Melee, 0),
        (i.horseman, AttackMode::Melee, 0),
    ] {
        let mut s = opening();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let home = at(6, 7);
        let id = spawn_unit(&mut w, A, kind, home, None);
        let before = SimRuntime::rebuild(w.state());
        let rating = |s: &GameState, rt: &SimRuntime, attacking| {
            evaluate_unit_strength(
                crate::World::from_parts(r, s, rt),
                id,
                attacking,
                mode,
                None,
                home,
                home,
            )
        };
        let base = [true, false].map(|atk| rating(w.state(), &before, atk));
        spawn_unit(&mut w, A, i.scout, at(5, 7), None);
        spawn_unit(&mut w, A, i.builder, at(5, 7), None);
        spawn_unit(&mut w, A, i.battering_ram, at(5, 7), None);
        spawn_unit(&mut w, PlayerId::new(1), i.archer, at(7, 7), None);
        spawn_unit(&mut w, A, i.spearman, at(8, 7), None);
        let rt = SimRuntime::rebuild(w.state());
        for (atk, value) in [true, false].into_iter().zip(base) {
            assert_eq!(
                rating(w.state(), &rt, atk) - value,
                bonus,
                "{kind:?}, attacking={atk}"
            );
        }
    }
}

#[test]
fn starting_unique_unit_scores_once_per_owner_even_before_founding() {
    let (r, ids) = stock_rules();
    let guard = r.leader(Some(Leader::Ambiorix)).unwrap().unit(ids.warrior);
    let key = crate::state::MomentKey::UniqueUnit(guard);
    let mut state = field(GameSpeed::Standard);
    let mut context = crate::SimRuntime::setup();
    // The Deity computer gets five guards. The second seat's ordinary
    // Warriors do not earn a moment. The human gets just one guard.
    participants(
        ids,
        &mut state.world_with_rules(r, &mut context),
        StockSetup {
            leaders: &[Leader::Ambiorix, Leader::Trajan, Leader::Ambiorix],
            difficulty: Deity,
            seats: &[
                SeatDifficulty::default(),
                SeatDifficulty::default(),
                SeatDifficulty {
                    human: true,
                    difficulty: None,
                },
            ],
            ..Default::default()
        },
        3,
        &[],
        &[at(2, 3), at(8, 3), at(5, 7)],
    );
    let human = PlayerId::new(2);
    assert_eq!(state.players().get(A).unwrap().units.len(), 6);
    assert_eq!(state.history(), &[(A, key), (human, key)]);
    for (id, expected) in [(A, 4), (PlayerId::new(1), 0), (human, 4)] {
        assert_eq!(crate::lifecycle::victory_score(r, &state, id), expected);
    }
    for purchase in [true, false] {
        let mut s = opening();
        assert_eq!(s.history(), &[(A, key)]);
        train(&mut s, guard, purchase);
        assert_eq!(s.players().get(A).unwrap().ages.era_score, 4);
    }
}

fn train(s: &mut GameState, kind: UnitKind, purchase: bool) {
    let (r, i) = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let settler = w.state().players().get(A).unwrap().units[0];
    let city = apply_found_city(i, &mut w, A, settler, at(3, 4), "Aduatuca".into());
    let item = ProductionItem::Unit(kind);
    if purchase {
        crate::economy::purchase(&mut w, city, item);
    } else {
        let cost = construction::production_cost_hundredths(r, w.state(), A, item);
        let order = crate::state::ProductionOrder {
            item,
            progress: 0,
            fraction: 0,
            cost,
        };
        crate::economy::queue::place_order(&mut w, city, order, false);
        assert_eq!(
            crate::economy::credit_production(&mut w, city, cost + 500),
            Some(item)
        );
    }
}

#[test]
fn training_uses_base_cost_before_unit_creation_and_excludes_purchases() {
    let (r, i) = stock_rules();
    let guard = r.leader(Some(Leader::Ambiorix)).unwrap().unit(i.warrior);
    for (kind, buy, ticks) in [
        (guard, false, 12 * 256),
        (guard, true, 0),
        (i.builder, false, 0),
        (i.scout, false, 6 * 256),
        (i.battering_ram, false, 13 * 256),
    ] {
        let mut s = opening();
        s.world_mut(&mut crate::SimRuntime::setup())
            .player_mut(A)
            .unwrap()
            .insert_tech(i.masonry);
        assert_eq!(
            s.players()
                .get(A)
                .unwrap()
                .civic_progress_precise(i.c_code_of_laws.index()),
            0
        );
        train(&mut s, kind, buy);
        assert_eq!(
            s.players()
                .get(A)
                .unwrap()
                .civic_progress_precise(i.c_code_of_laws.index()),
            ticks * crate::state::income::TICK,
            "{kind:?} purchase={buy}"
        );
    }
    let mut s = opening_at(GameSpeed::Online);
    train(&mut s, i.slinger, false);
    // 35 production becomes 17 at Online speed. 20% gives 870 Q8 ticks.
    assert_eq!(
        s.players()
            .get(A)
            .unwrap()
            .civic_progress_precise(i.c_code_of_laws.index()),
        870 * crate::state::income::TICK
    );
}

#[test]
fn training_adds_culture_to_existing_inspiration_progress() {
    let (r, i) = stock_rules();
    let mut s = opening();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(A).unwrap();
    p.insert_civic(i.c_code_of_laws);
    p.set_current_civic(Some(i.c_craftsmanship));
    assert!(crate::progression::boost_civic(
        &mut w,
        A,
        i.c_craftsmanship
    ));
    let progress =
        |s: &GameState| s.players().get(A).unwrap().civic_progress[i.c_craftsmanship.index()];
    // The inspiration rounds through the Q8 ratio 102/256.
    assert_eq!(progress(&s), 1500);
    train(
        &mut s,
        r.leader(Some(Leader::Ambiorix)).unwrap().unit(i.warrior),
        false,
    );
    assert_eq!(progress(&s), 2700);
}

#[test]
fn mine_claims_vacant_land_only_within_three_tiles_of_its_city() {
    let (r, i) = stock_rules();
    let b = PlayerId::new(1);
    for (leader, kind, claims) in [
        (Some(Leader::Ambiorix), i.mine, true),
        (Some(Leader::Ambiorix), i.farm, false),
        (None, i.mine, false),
    ] {
        let mut state = opening();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.player_mut(A).unwrap().set_leader(leader);
        w.player_mut(A).unwrap().insert_tech(i.mining);
        let home = apply_found_city(i, &mut w, A, UnitId::NONE, at(3, 4), String::new());
        let foreign = apply_found_city(i, &mut w, b, UnitId::NONE, at(9, 4), String::new());
        let site = at(6, 4);
        w.claim_plot_for_city(home, site);
        w.claim_plot_for_city(foreign, at(5, 4));
        w.set_terrain(site, Terrain::Grassland, kind == i.mine);
        let builder = spawn_unit(&mut w, A, i.builder, site, None);
        assert_eq!(
            construction::can_build_improvement(r, w.state(), A, builder, kind),
            Ok(site)
        );
        construction::apply_build_improvement(i, &mut w, builder, site, kind);
        let board = w.state().board();
        assert_eq!(board.city_owner(at(5, 4)), Some(foreign));
        for y in [3, 5] {
            assert_eq!(board.city_owner(at(5, y)), claims.then_some(home));
            assert_eq!(board.owner(at(6, y)), None);
        }
        assert_eq!(board.owner(at(7, 4)), None);
        assert_eq!(
            w.state().diplomacy().get(A, b).history.tiles_culture_bombed,
            0
        );
    }
}

#[test]
fn gaul_suzerain_mine_claims_for_the_host_city_state() {
    let (r, i) = stock_rules();
    let minor = PlayerId::new(1);
    let mut state = field(GameSpeed::Standard);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    participants(
        i,
        &mut w,
        StockSetup {
            leaders: &[Leader::Ambiorix],
            ..Default::default()
        },
        1,
        &[Akkad],
        &[at(3, 4), at(9, 4)],
    );
    let settler = w.state().players().get(minor).unwrap().units[0];
    let host = apply_found_city(i, &mut w, minor, settler, at(9, 4), String::new());
    w.set_met(A, minor);
    w.add_envoys(A, minor, 3);
    w.player_mut(A).unwrap().insert_tech(i.mining);
    let site = at(8, 4);
    w.set_terrain(site, Terrain::Grassland, true);
    let builder = spawn_unit(&mut w, A, i.builder, site, None);
    assert_eq!(
        construction::can_build_improvement(r, w.state(), A, builder, i.mine),
        Ok(site)
    );
    assert_eq!(w.state().board().owner(at(7, 4)), None);
    construction::apply_build_improvement(i, &mut w, builder, site, i.mine);
    assert_eq!(w.state().board().city_owner(at(7, 4)), Some(host));
    assert_eq!(w.state().board().owner(at(7, 4)), Some(minor));
}
