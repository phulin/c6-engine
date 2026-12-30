//! The ledger reports formation awards, not the units in the levy.
//! Vary the cohort separately from the observed event sequence.
use super::*;
use crate::diplomacy::levy;
use crate::state::MomentKey;
use c6_core::TechKind;
use c6_rules::MilitaryFormation::{Army, Corps, Single};

#[test]
fn gotm_222_levy_restores_rank_before_upgrade_and_counts_the_third_formation() {
    let r = stock_rules();
    for rank in [Single, Corps, Army] {
        let mut s = GameState::new(
            1,
            1,
            500,
            Board::new(10, 8, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let [actor, minor] = [PlayerKind::Major, PlayerKind::CityState].map(|kind| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                kind,
                80,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                c6_core::GovernmentKind::Chiefdom,
            ))
        });
        crate::traits::initialize(&mut w, actor, r.leader(Some(Leader::Shaka)).unwrap());
        let center = PlotId::new(44);
        crate::lifecycle::apply_found_city(&mut w, minor, UnitId::NONE, center, String::new());
        w.set_met(actor, minor);
        w.add_envoys(actor, minor, 3);
        let player = w.player_mut(actor).unwrap();
        player.set_gold(500000);
        let impi = r.units.iter().find(|u| u.key == "zulu_impi").unwrap();
        player.techs.insert(impi.prereq_tech.unwrap().index());
        let combined = r
            .techs
            .iter()
            .find(|t| t.key == "combined_arms")
            .unwrap()
            .kind;
        for plot in [44, 45, 43] {
            let unit = crate::world::spawn_unit(
                &mut w,
                minor,
                c6_core::UnitKind::Spearman,
                PlotId::new(plot),
                None,
            );
            w.edit_unit(unit, |u| u.formation = rank);
        }
        let mut live = SimRuntime::live(&s, r);
        let mut w = s.world_with_rules(r, &mut live);
        crate::visibility::refresh_all(&mut w);
        let score = |s: &GameState| s.players().get(actor).unwrap().ages.era_score;
        let before = score(w.state());
        let price = levy::prepare(r, w.state(), actor, minor).unwrap();
        levy::apply(&mut w, actor, minor, price);
        let p = w.state().players().get(actor).unwrap();
        let formed = rank != Single;
        assert_eq!(score(w.state()) - before, 1 + 2 * u32::from(formed));
        assert_eq!(
            w.state()
                .history()
                .contains(&(actor, MomentKey::Formation { naval: false, rank })),
            formed
        );
        assert_eq!(
            p.civic_boosts
                .contains(c6_core::CivicKind::Mobilization.index()),
            rank == Corps
        );
        assert_eq!(p.tech_boosts.contains(combined.index()), rank == Army);
        let unit = levy::contract(w.state(), actor, minor).unwrap().units[0];
        let encoded = serde_json::to_vec(w.state()).unwrap();
        let mut restored: GameState = serde_json::from_slice(&encoded).unwrap();
        let mut changes = crate::SimRuntime::setup();
        let mut w = restored.world_mut(&mut changes);
        w.edit_unit(unit, |u| u.movement = u.movement_start);
        let order = economy::actions::prepare_upgrade(r, w.state(), actor, unit).unwrap();
        let previous = score(w.state());
        let new = economy::actions::apply_upgrade(&mut w, actor, order);
        assert_eq!(w.state().units().get(new).unwrap().kind, impi.kind);
        assert_eq!(w.state().units().get(new).unwrap().formation, rank);
        assert!(w.state().diplomacy().is_levied(new));
        let replacement = w.state().units().get(new).unwrap();
        assert!(
            replacement.has_moved && replacement.acted_this_turn && replacement.movement.is_zero()
        );
        // The Impi is created before levy status returns. Reapplying
        // a previously awarded rank awards no second formation moment.
        assert_eq!(score(w.state()) - previous, 4);
        assert!(
            w.state()
                .history()
                .contains(&(actor, MomentKey::UniqueUnit(impi.kind)))
        );
    }
}

#[test]
#[ignore = "requires C6_GOTM_222 and C6_GOTM_222_MOMENTS from extract.py and moments.py"]
fn gotm_222_historic_moments() {
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let rows = moments.as_array().unwrap();
    let r = stock_rules();
    let feudalism = r.civics.iter().find(|d| d.key == "feudalism").unwrap();
    for (turn, key, index) in [
        (
            57,
            "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST",
            r.tech(TechKind::HorsebackRiding).collection_index,
        ),
        (
            78,
            "MOMENT_CIVIC_CULTURVATED_IN_ERA_FIRST",
            feudalism.collection_index,
        ),
        (
            79,
            "MOMENT_TECH_RESEARCHED_IN_ERA_FIRST",
            r.tech(TechKind::Apprenticeship).collection_index,
        ),
    ] {
        let row = rows
            .iter()
            .find(|m| m["seat"] == 0 && m["turn"] == turn && m["kind"] == key)
            .unwrap();
        assert_eq!(row["extra"][1][1], index);
    }
    for (turn, key, plot, points) in [
        (
            82,
            "DISTRICT_CONSTRUCTED_HIGH_ADJACENCY_CAMPUS",
            Some(1648),
            3,
        ),
        (99, "BUILDING_CONSTRUCTED_PAST_ERA_WONDER", Some(1510), 3),
        (99, "GREAT_PERSON_CREATED_GAME_ERA", Some(1578), 1),
        (102, "DISTRICT_CONSTRUCTED_FIRST_UNIQUE", Some(1654), 4),
        (116, "FORMATION_CORPS_FIRST_IN_WORLD", None, 2),
        (121, "UNIT_CREATED_FIRST_UNIQUE", None, 4),
        (127, "CITY_TRANSFERRED_DISLOYAL_FREE_CITY", Some(2322), 2),
        (154, "PLAYER_LEVIED_MILITARY", None, 1),
        (169, "FORMATION_ARMY_FIRST_IN_WORLD", None, 2),
    ] {
        let name = format!("MOMENT_{key}");
        let row = rows
            .iter()
            .find(|m| m["seat"] == 0 && m["turn"] == turn && m["kind"] == name)
            .unwrap();
        assert_eq!(row["score"], points);
        if let Some(n) = plot {
            assert_eq!(num(&row["x"]) + 74 * num(&row["y"]), n);
        }
        let total: i64 = rows
            .iter()
            .filter(|m| m["seat"] == 0 && m["turn"] == turn)
            .map(|m| m["score"].as_i64().unwrap())
            .sum();
        let score = |t: usize| pair["graphs"]["ERASCORE"][t - 1][1].as_f64().unwrap();
        assert_eq!(score(turn + 1) - score(turn), total as f64, "T{turn}");
    }
}

#[test]
#[ignore = "requires C6_GOTM_222 and C6_GOTM_222_RATINGS from extract.py and ratings_222.py"]
fn gotm_222_trained_weapon_peaks() {
    use c6_rules::AttackMode::*;
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let peaks = read("C6_GOTM_222_RATINGS");
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut matches = Vec::new();
    let mut plot = pair["cities"].as_array().unwrap().iter();
    // Vary rank independently for each recorded siege type. Positions
    // are supplied and do not affect the intrinsic weapons.
    for key in ["trebuchet", "bombard", "artillery"] {
        let name = format!("UNIT_{}", key.to_uppercase());
        assert!(num(&pair["totals"]["UnitsTrainedByType"][name]) > 0);
        let kind = r.units.iter().find(|d| d.key == key).unwrap().kind;
        let at = PlotId::new(num(&plot.next().unwrap()["plot"]));
        let id = crate::world::spawn_unit(&mut w, actor, kind, at, None);
        for rank in [Single, Corps, Army] {
            w.edit_unit(id, |u| u.formation = rank);
            crate::combat::history::trained(&mut w, id);
            let s = w.state();
            let unit = s.units().get(id).unwrap();
            let rating = |method| crate::combat::weapon_strength(r, s, unit, method);
            if peaks["bombard"] == rating(Bombard) {
                assert!(rating(Melee) <= num(&peaks["melee"]) as i32);
                assert!(rating(Ranged) <= num(&peaks["ranged"]) as i32);
                matches.push((key, rank, rating(Bombard), rating(Melee)));
            }
        }
    }
    assert_eq!(matches, [("artillery", Army, 97, 82)]);
    assert_eq!(
        peaks["bombard"],
        w.state()
            .players()
            .get(actor)
            .unwrap()
            .highest_bombard_strength
    );
}

#[test]
#[ignore = "requires GOTM 222 pair, ratings and moments"]
fn gotm_222_submission_force_after_the_activation_snapshot() {
    use crate::combat::history;
    use c6_rules::Era;
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let saved = read("C6_GOTM_222_RATINGS");
    let moments = read("C6_GOTM_222_MOMENTS");
    let mut s = load_map(&pair, "end", Leader::Shaka);
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut battles = Vec::new();
    for m in moments
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["turn"] == 211 && m["seat"] == 0 && m["kind"] == "MOMENT_BATTLE_FOUGHT")
    {
        assert!(
            m["extra"]
                .as_array()
                .unwrap()
                .iter()
                .any(|e| e[0] == 1306798379 && e[1] == Era::Atomic as u32)
        );
        battles.push(num(&m["x"]) + 74 * num(&m["y"]));
    }
    assert_eq!(battles, [2602, 1238, 2602]);
    let rider = saved["combat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["slot"] == 39)
        .unwrap();
    assert_eq!(rider["moved"], false);
    let cavalry = r
        .units
        .iter()
        .find(|d| rider["kind"] == d.key)
        .unwrap()
        .kind;
    let mut control = w.state().clone();
    let mut changes = crate::SimRuntime::setup();
    let mut c = control.world_mut(&mut changes);
    let id = crate::world::spawn_unit(
        &mut c,
        actor,
        cavalry,
        PlotId::new(num(&rider["plot"])),
        None,
    );
    c.edit_unit(id, |u| {
        u.formation = Corps;
        u.embarked = true;
        u.movement = MovementPoints::from_whole(2);
        u.movement_start = u.movement;
    });
    let player = w.player_mut(actor).unwrap();
    player.era = Era::Atomic;
    let known = saved["techs"][0]["known"].as_array().unwrap();
    for (index, before, points) in [(31, 2, 3), (39, 3, 5), (49, 5, 6)] {
        assert!(known.iter().any(|v| num(v) == index));
        let tech = r
            .techs
            .iter()
            .find(|t| u32::from(t.collection_index) == index)
            .unwrap();
        player.techs.insert(tech.kind.index());
        // Controlled grant sequence, independent of the closing snapshot.
        assert!(!c.state().units().get(id).unwrap().has_moved);
        crate::progression::grant_technology(&mut c, actor, tech.kind);
        let u = c.state().units().get(id).unwrap();
        assert!(u.has_moved);
        assert_eq!(u.movement, MovementPoints::from_whole(before));
        let maximum = crate::movement::max_movement(r, c.state(), id);
        assert_eq!(maximum, MovementPoints::from_whole(points));
        c.edit_unit(id, |u| {
            u.movement = maximum;
            u.movement_start = maximum;
            u.has_moved = false;
        });
    }
    // Use only the reported whole gold. The sub-gold remainder is unknown.
    player.set_gold(
        pair["turns"].as_array().unwrap().last().unwrap()["stats"]["Gold"]
            .as_i64()
            .unwrap()
            * 100,
    );
    let mut ranks = [0; 3];
    let mut ready = vec![];
    let mut promotions = 0;
    let mut spent = Vec::new();
    for row in saved["combat"].as_array().unwrap() {
        let def = r.units.iter().find(|d| row["kind"] == d.key).unwrap();
        let plot = PlotId::new(num(&row["plot"]));
        let rank = num(&row["rank"]) as usize;
        ranks[rank] += 1;
        let embarked = w.state().board().is_navigable_water(plot);
        assert_eq!(embarked, row["slot"] == 39);
        let id = crate::world::spawn_unit(&mut w, actor, def.kind, plot, None);
        w.edit_unit(id, |u| {
            u.formation = [Single, Corps, Army][rank];
            u.hp -= num(&row["damage"]) as i16;
            u.embarked = embarked;
            u.xp = num(&row["xp"]) as u16;
            u.level = num(&row["level"]) as u8 - 1;
            for key in row["promotions"].as_array().unwrap() {
                let p = r.promotions.iter().find(|p| key == &p.key).unwrap();
                assert_eq!(p.unit_class, def.promotion_class);
                u.promotions.insert(p.kind.index());
                promotions += 1;
            }
            if u.can_promote() {
                ready.push(num(&row["slot"]));
            }
        });
        if embarked {
            assert_eq!(plot, PlotId::new(1921));
            assert_eq!(row["moves_q8"], 6 * 256);
            let u = w.state().units().get(id).unwrap();
            assert_eq!(crate::movement::base_moves(r, w.state(), u), 6);
            assert_eq!(
                crate::movement::max_movement(r, w.state(), id).q8(),
                num(&row["moves_q8"])
            );
        }
        if row["attacks"] == 0 {
            assert_eq!(row["moves_q8"], 0);
            spent.push((num(&row["slot"]), plot.raw()));
        }
    }
    // These are the counters at submission, not a log of attack orders.
    assert_eq!(spent, [(9, 1238), (12, 2602), (38, 2678)]);
    assert_eq!(ranks, [5, 2, 16]);
    assert_eq!(promotions, 39);
    assert_eq!(ready, [12, 38, 46]);
    // Recompute on the submitted force. This is later than the actual
    // Stats snapshot. Three battle locations cannot recover starting HP.
    history::snapshot(&mut w, actor);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(p.land_military_strength, 1392);
    assert_eq!(p.military_strength_without_gold, 1393);
    assert_eq!(p.military_strength, 1568);
    assert_eq!(saved["air"], p.air_military_strength);
    assert_eq!(saved["naval"], p.naval_military_strength);
    assert_eq!(
        saved["gold"],
        p.military_strength - p.military_strength_without_gold
    );
    assert_eq!(saved["land"], 1346);
    assert_eq!(saved["total"], 1521);
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings extracted with --start"]
fn gotm_222_opening_military_snapshot() {
    let read = |k| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(k).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let saved = &read("C6_GOTM_222_RATINGS")["opening"];
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Shaka);
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for row in saved["units"].as_array().unwrap() {
        let kind = r.units.iter().find(|d| row["kind"] == d.key).unwrap().kind;
        let at = PlotId::new(num(&row["plot"]));
        crate::world::spawn_unit(&mut w, actor, kind, at, None);
    }
    w.player_mut(actor)
        .unwrap()
        .set_gold(pair["turns"][0]["stats"]["Gold"].as_i64().unwrap() * 100);
    crate::combat::history::snapshot(&mut w, actor);
    let p = w.state().players().get(actor).unwrap();
    assert_eq!(saved["total"], p.military_strength);
    assert_eq!(
        saved["gold"],
        p.military_strength - p.military_strength_without_gold
    );
    assert_eq!(saved["land"], p.land_military_strength);
    assert_eq!(saved["air"], p.air_military_strength);
    assert_eq!(saved["naval"], p.naval_military_strength);
    assert_eq!(saved["melee"], p.highest_melee_strength);
    assert_eq!(saved["ranged"], p.highest_ranged_strength);
    assert_eq!(saved["bombard"], p.highest_bombard_strength);
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with the v28 sight tables"]
fn gotm_222_submission_battery_sight_and_escort_allowances() {
    use crate::state::{PolicyPlacement, PolicyPosition};
    use crate::{MovementOrder, movement};
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let mut state = load_map(&pair, "end", Leader::Shaka);
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let center = PlotId::new(2602);
    let city =
        crate::lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, center, String::new());
    assert!(
        ratings["policies"]["slots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|card| card["key"] == "logistics")
    );
    w.player_mut(actor)
        .unwrap()
        .set_policy_slots(&[PolicyPlacement {
            policy: r
                .policies
                .iter()
                .find(|p| p.key == "logistics")
                .unwrap()
                .kind,
            position: PolicyPosition {
                slot: c6_rules::PolicySlotKind::Military,
                index: 0,
            },
        }]);
    let rows = ratings["battery"].as_array().unwrap();
    let row = |slot: u32| rows.iter().find(|v| v["slot"] == slot).unwrap();
    let [convoy, tank, officer, gun, other, balloon] = [1, 12, 31, 37, 38, 42].map(|slot| {
        let v = row(slot);
        let def = r.units.iter().find(|d| v["kind"] == d.key).unwrap();
        let plot = PlotId::new(num(&v["plot"]));
        assert_eq!(pair["end"]["plots"][plot.index()]["o"], 0);
        if w.state().board().owner(plot).is_none() {
            w.claim_plot_for_city(city, plot);
        }
        let id = crate::world::spawn_unit(&mut w, actor, def.kind, plot, None);
        w.edit_unit(id, |u| {
            // Keep the saved formation flag separate from the personal
            // balance. The earlier activation allowance is not recorded.
            u.has_moved = v["moved"].as_bool().unwrap();
            assert_eq!(u.has_moved, matches!(slot, 12 | 31 | 38));
            u.movement = MovementPoints::from_q8(num(&v["moves_q8"]));
            u.movement_start = u.movement;
            u.attacks_remaining = num(&v["attacks"]) as u8;
            if def.is_combat() {
                let combat = ratings["combat"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|a| a["slot"] == slot)
                    .unwrap();
                assert_eq!(combat["rank"], 2);
                u.formation = Army;
                u.hp -= num(&combat["damage"]) as i16;
            }
        });
        id
    });
    // Supply the Modern commander from Shaka's T199 recruitment.
    let person = c6_rules::great_people::individuals()
        .find(|(_, d)| d.key == "tupac_amaru")
        .unwrap()
        .0;
    w.great_people_mut()
        .past
        .push(crate::state::great_people::Past {
            cost: 855,
            person,
            turn: 199,
            recipient: Some((actor, officer)),
        });
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let s = sim.state();
    for (slot, id, maximum) in [
        (1, convoy, 6),
        (12, tank, 7),
        (31, officer, 5),
        (37, gun, 4),
        (38, other, 4),
        (42, balloon, 3),
    ] {
        let saved = row(slot);
        let u = s.units().get(id).unwrap();
        assert_eq!(
            movement::max_movement(r, s, id),
            MovementPoints::from_whole(maximum),
            "slot {slot}"
        );
        assert_eq!(
            maximum,
            u32::from(r.unit(u.kind).base_movement)
                + 1
                + num(&saved["extra"])
                + num(&saved["clear"])
        );
        assert_eq!(
            u32::from(gp::military::commanded(r, s, u, u.plot)),
            num(&saved["general"])
        );
        if slot == 37 || slot == 38 {
            assert_eq!(
                combat::attack_range(
                    crate::World::from_parts(r, s, sim.runtime()),
                    u,
                    AttackMode::Bombard
                ),
                num(&saved["reach"])
            );
        }
        let mut seen = Vec::new();
        visibility::units::Source::resolve(r, s, u)
            .visit(r, s.board(), s.districts(), |p, _| seen.push(p));
        assert_eq!(saved["seen"], serde_json::json!(seen), "slot {slot}");
    }
    assert_eq!(row(38)["reach"], 3);
    assert_eq!(row(38)["seen"].as_array().unwrap().len(), 18);
    assert_eq!(row(42)["seen"].as_array().unwrap().len(), 37);
    // Grant an unrelated technology in an independent control. The
    // increased allowances already exist at these saved positions.
    let mut research = sim.snapshot();
    let mut w = research.world_mut(&mut context);
    crate::progression::grant_technology(&mut w, actor, TechKind::Mining);
    for (id, points) in [(gun, 3), (convoy, 5), (balloon, 2)] {
        let u = w.state().units().get(id).unwrap();
        assert!(u.has_moved);
        assert_eq!(u.movement, MovementPoints::from_whole(points));
    }

    // Separate controls on the submitted terrain. Supply a pre-existing
    // link before Logistics increases the maximum, and vary the issuer.
    for (rank, result) in [(Single, Corps), (Corps, Army)] {
        let mut branch = sim.snapshot();
        let mut w = branch.world_mut(&mut context);
        let unlock = r
            .leader(Some(Leader::Shaka))
            .unwrap()
            .formation_unlocks
            .unwrap()
            .1;
        for civic in unlock {
            w.player_mut(actor).unwrap().civics.insert(civic.index());
        }
        let kind = w.state().units().get(gun).unwrap().kind;
        let primary = crate::world::spawn_unit(&mut w, actor, kind, PlotId::new(2677), None);
        w.edit_unit(primary, |u| u.formation = rank);
        w.edit_unit(gun, |u| u.formation = Single);
        w.link_escort(gun, convoy);
        assert!(!w.state().units().get(convoy).unwrap().has_moved);
        let mut trial = Simulator::from_snapshot(branch).with_runtime_verification(true);
        trial
            .execute(
                actor,
                Command::Unit(UnitOrder::MergeUnits {
                    primary,
                    reinforcement: gun,
                }),
            )
            .unwrap();
        let units = trial.state().units();
        let survivor = units.get(convoy).unwrap();
        assert!(survivor.escort.is_none() && survivor.has_moved);
        assert_eq!(survivor.movement, MovementPoints::from_whole(5));
        assert_eq!(units.get(primary).unwrap().formation, result);
        assert!(units.get(primary).unwrap().movement.is_zero());
        assert!(units.get(gun).is_none());
    }

    // Neither link nor split is asserted to be a historical order.
    sim.execute(
        actor,
        Command::Movement(MovementOrder::Escort {
            guard: gun,
            charge: convoy,
        }),
    )
    .unwrap();
    let mut sim = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    for id in [gun, convoy] {
        assert!(sim.state().units().get(id).unwrap().has_moved);
    }
    sim.execute(
        actor,
        Command::Movement(MovementOrder::BreakEscort { unit: convoy }),
    )
    .unwrap();
    for (id, points) in [(gun, 3), (convoy, 5)] {
        let u = sim.state().units().get(id).unwrap();
        assert!(u.has_moved);
        assert_eq!(u.movement, MovementPoints::from_whole(points));
    }
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with v1 formations"]
fn gotm_222_cavalry_replacement_movement() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let slot = ratings["combat"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["slot"] == 26)
        .unwrap();
    assert_eq!(slot["kind"], "cavalry");
    let plot = PlotId::new(num(&slot["plot"]));
    assert_eq!(plot.index(), 1237);
    assert_eq!(pair["end"]["plots"][plot.index()]["o"], 0);
    // A controlled way to spend all movement while retaining the attack.
    // The closing counters do not identify the order or a predecessor.
    let mut state = load_map(&pair, "end", Leader::Shaka);
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(1235),
        String::new(),
    );
    w.claim_plot_for_city(city, plot);
    let cavalry = r.units.iter().find(|d| slot["kind"] == d.key).unwrap();
    let courser = r.units.iter().find(|d| d.key == "courser").unwrap();
    let old = crate::world::spawn_unit(&mut w, actor, courser.kind, plot, None);
    let p = w.player_mut(actor).unwrap();
    p.techs.insert(cavalry.prereq_tech.unwrap().index());
    p.set_gold(100000);
    let order = economy::actions::prepare_upgrade(r, w.state(), actor, old).unwrap();
    let id = economy::actions::apply_upgrade(&mut w, actor, order);
    let s = Simulator::from_snapshot(state).with_runtime_verification(true);
    let u = s.state().units().get(id).unwrap();
    assert_eq!(u.kind, cavalry.kind);
    assert_eq!(u.formation, Single);
    assert_eq!(slot["rank"], 0);
    assert_eq!(slot["xp"], u.xp);
    assert_eq!(slot["damage"], Unit::MAX_HP - u.hp);
    assert_eq!(slot["attacks"], u.attacks_remaining);
    assert_eq!(slot["moved"], u.has_moved);
    assert_eq!(u.movement, MovementPoints::from_q8(num(&slot["moves_q8"])));
}
