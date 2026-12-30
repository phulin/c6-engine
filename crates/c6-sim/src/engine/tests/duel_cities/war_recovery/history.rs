//! Trace the combat signal separately from weariness and occupation.
use super::*;
use crate::combat::strikes::Site as StrikeSite;
use crate::{UnitOrder, combat::history};
use c6_core::PlotId;
use c6_core::UnitKind;
use c6_rules::MilitaryFormation;

fn replay(sim: &mut Simulator, order: Command) {
    let actor = sim.state().active_player();
    let state = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut copy = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert_eq!(
        sim.execute(actor, order.clone()).unwrap(),
        copy.execute(actor, order).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

fn scores(s: &GameState) -> [i32; 2] {
    [(ROME, CHINA), (CHINA, ROME)].map(|(a, b)| s.diplomacy().get(a, b).war_score_q8)
}

fn ring(s: &GameState, city: CityId) -> Vec<PlotId> {
    let c = s.cities().get(city).unwrap();
    c.territory
        .iter()
        .copied()
        .filter(|&plot| {
            plot != c.plot
                && s.board().is_passable_land(plot)
                && !s.units().iter().any(|(_, u)| u.plot == plot)
        })
        .collect()
}

#[test]
fn promoted_guard_and_worker_then_pillage_leave_one_primary_kill() {
    let (campaign, _) = declare();
    let mut s = campaign.snapshot();
    let rome = capital(&s, ROME);
    let home = s.cities().get(rome).unwrap().plot;
    let plots = ring(&s, rome);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Warrior, plots[0], None);
    w.edit_unit(guard, |u| {
        u.level = 2;
        u.hp = 1;
    });
    let builder = spawn_unit(&mut w, ROME, UnitKind::Builder, plots[0], None);
    w.link_escort(guard, builder);
    let attacker = spawn_unit(&mut w, CHINA, UnitKind::Warrior, home, None);
    let pillager = spawn_unit(&mut w, CHINA, UnitKind::Warrior, plots[1], None);
    w.set_improvement(plots[1], c6_core::ImprovementKind::Mine);
    let mut sim = resume(&s, CHINA, 1);
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Melee,
            plot: plots[0],
        }),
    );
    assert!(sim.state().units().get(builder).is_none());
    assert_eq!(scores(sim.state()), [-14 * 256, 14 * 256]);
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Pillage { unit: pillager }),
    );
    assert!(sim.state().board().is_improvement_pillaged(plots[1]));
    assert_eq!(scores(sim.state()), [-14 * 256, 14 * 256]);
}

#[test]
fn melee_hit_and_lethal_bombard_use_observed_yields_but_transfer_removes_the_old_id() {
    let r = stock_rules();
    for (mode, hp, rate) in [
        (AttackMode::Melee, 200, 5),
        (AttackMode::Ranged, 1, 76),
        (AttackMode::Melee, 1, 0),
    ] {
        let (campaign, city) = declare();
        let mut s = campaign.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let plot = w.state().cities().get(city).unwrap().plot;
        let from = ring(w.state(), city)[0];
        let kind = if mode == AttackMode::Melee {
            UnitKind::Warrior
        } else {
            UnitKind::Archer
        };
        let attacker = spawn_unit(&mut w, CHINA, kind, from, None);
        w.edit_city(city, |c| c.hp = hp);
        visibility::refresh_all(&mut w);
        for actor in [ROME, CHINA] {
            history::survey(&mut w, actor);
        }
        let y = economy::city_yields(r, w.state(), city);
        let value = 450 + 50 + 7 * (y.production / 100 + y.science / 100 + y.culture / 100);
        w.edit_city(city, |c| c.population = 11);
        let mut sim = resume(&s, CHINA, 1);
        replay(
            &mut sim,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode,
                plot,
            }),
        );
        assert_eq!(
            scores(sim.state()),
            [-value * rate, value * rate],
            "{mode:?} hp {hp}"
        );
        assert_eq!(
            sim.state().cities().get(city).unwrap().owner == CHINA,
            rate == 0
        );
    }
}

#[test]
fn losses_decay_on_each_peace_activation_and_redeclaration_resets_both() {
    let (mut sim, city) = occupied();
    let mut context = crate::SimRuntime::setup();
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.change_war_score_q8(CHINA, ROME, 1000 * 256 + 1);
    w.change_war_score_q8(ROME, CHINA, -1000 * 256);
    history::survey(&mut w, CHINA);
    assert_eq!(scores(w.state()), [-1000 * 256, 1000 * 256 + 1]);
    sim = resume(&s, CHINA, 11);
    peace(&mut sim, city, CitySettlement::Cede);
    assert_eq!(scores(sim.state()), [-1000 * 256, 1000 * 256 + 1]);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    history::survey(&mut w, CHINA);
    assert_eq!(scores(w.state()), [-1000 * 256, 900 * 256 + 1]);
    history::survey(&mut w, ROME);
    assert_eq!(scores(w.state()), [-990 * 256, 900 * 256 + 1]);
    let mut sim = resume(&s, CHINA, 32);
    replay(
        &mut sim,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: ROME }),
    );
    assert_eq!(scores(sim.state()), [0, 0]);
}

#[test]
fn formation_training_and_upgrade_keep_peaks_after_losses_and_strength_waits_for_activation() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let plots = ring(&s, city);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let veteran = economy::construction::grant_formation(
        &mut w,
        city,
        UnitKind::Slinger,
        MilitaryFormation::Army,
    )
    .unwrap();
    w.move_unit(veteran, plots[0]);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Archery.index());
    w.player_mut(ROME).unwrap().set_gold(100000);
    assert_eq!(
        w.state()
            .players()
            .get(ROME)
            .unwrap()
            .highest_melee_strength,
        22
    );
    let mut sim = resume(&s, ROME, 1);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::UpgradeUnit { unit: veteran }),
    );
    let mut s = sim.snapshot();
    let p = s.players().get(ROME).unwrap();
    assert_eq!(
        (p.highest_melee_strength, p.highest_ranged_strength),
        (32, 42)
    );
    assert_eq!(p.land_military_strength, 20);
    let archer = *p
        .units
        .iter()
        .find(|&&id| s.units().get(id).unwrap().kind == UnitKind::Archer)
        .unwrap();
    let mut w = s.world_mut(&mut context);
    w.edit_unit(archer, |u| u.hp = 51);
    let other = spawn_unit(&mut w, ROME, UnitKind::Archer, plots[1], None);
    // Place an already activated resting unit beside the fresh upgrade.
    // Only the resting unit heals on the wrap before Stats reads its HP.
    w.edit_unit(other, |u| {
        u.hp = 51;
        u.eligible_to_heal = true;
    });
    let water = (0..w.state().board().plot_count())
        .map(|i| PlotId::new(i as u32))
        .find(|&p| w.state().board().is_navigable_water(p))
        .unwrap();
    spawn_unit(&mut w, ROME, UnitKind::Galley, water, None);
    let previous = w
        .state()
        .players()
        .iter()
        .find(|(_, p)| p.kind == crate::state::PlayerKind::Barbarian)
        .unwrap()
        .0;
    let mut sim = resume(&s, previous, 1);
    replay(&mut sim, Command::EndTurn);
    assert_eq!(sim.state().active_player(), ROME);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    assert_eq!(w.state().units().get(archer).unwrap().hp, 51);
    assert_eq!(w.state().units().get(other).unwrap().hp, 66);
    // 37.92 Archer strength plus a Warrior and Galley. The fractional
    // treasury share survives until the combined score is truncated.
    for (gold, expected) in [(1200, 87), (1800, 88)] {
        w.player_mut(ROME).unwrap().set_gold(gold);
        crate::combat::history::snapshot(&mut w, ROME);
        assert_eq!(
            w.state()
                .players()
                .get(ROME)
                .unwrap()
                .military_strength_without_gold,
            expected
        );
    }
    w.remove_unit(archer);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(p.land_military_strength, 20 + 37);
    assert_eq!(p.military_strength_without_gold, 88);
    assert_eq!(p.military_strength, 89);
    assert_eq!(p.naval_military_strength, 30);
    assert_eq!(p.air_military_strength, 0);
    assert_eq!(p.highest_melee_strength, 32);
    // Aircraft contribute to power without setting any trained peak.
    let bomber = r.units.iter().find(|d| d.key == "bomber").unwrap();
    let id = spawn_unit(&mut w, ROME, bomber.kind, plots[0], None);
    w.edit_unit(id, |u| u.hp = 51);
    history::trained(&mut w, id);
    assert_eq!(
        w.state().players().get(ROME).unwrap().air_military_strength,
        0
    );
    history::snapshot(&mut w, ROME);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(
        p.air_military_strength,
        i32::from(bomber.melee.max(bomber.ranged)) * 51 / 100
    );
    assert_eq!(p.highest_bombard_strength, 0);
    assert_eq!(p.highest_melee_strength, 32);
}

#[test]
fn dead_attacker_takes_precedence_over_city_damage_and_battery_credits_its_owner() {
    let (campaign, city) = declare();
    let mut s = campaign.snapshot();
    let plots = ring(&s, city);
    let plot = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let attacker = spawn_unit(&mut w, CHINA, UnitKind::Warrior, plots[0], None);
    w.edit_unit(attacker, |u| u.hp = 1);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::Building(c6_core::BuildingKind::AncientWalls),
    );
    w.edit_city(city, |c| c.strikes_remaining = 1);
    let mut sim = resume(&s, CHINA, 1);
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Melee,
            plot,
        }),
    );
    assert_eq!(scores(sim.state()), [10 * 256, -10 * 256]);
    let mut sim = resume(&s, ROME, 1);
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), attacker)),
    );
    assert_eq!(scores(sim.state()), [10 * 256, -10 * 256]);
}

#[test]
fn only_initialized_opponents_decay_and_the_last_fraction_stops_at_zero() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.change_war_score_q8(ROME, CHINA, -5);
    history::survey(&mut w, ROME);
    assert_eq!(scores(w.state()), [-5, 0]);
    w.set_war(ROME, CHINA, true);
    assert_eq!(scores(w.state()), [0, 0]);
    w.change_war_score_q8(ROME, CHINA, -5);
    w.end_war(ROME, CHINA, false);
    history::survey(&mut w, ROME);
    assert_eq!(scores(w.state()), [0, 0]);
}

#[test]
fn delayed_strength_preserves_wounds_rank_and_embarkation_until_sweep() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ROME).unwrap().leader = Some(c6_rules::Leader::Shaka);
    let plots = ring(w.state(), capital(w.state(), ROME));
    history::snapshot(&mut w, ROME);
    let baseline = w
        .state()
        .players()
        .get(ROME)
        .unwrap()
        .land_military_strength;
    let corps = spawn_unit(&mut w, ROME, UnitKind::Infantry, plots[0], None);
    w.edit_unit(corps, |u| {
        u.formation = MilitaryFormation::Corps;
        u.hp = 51;
    });
    let water = w
        .state()
        .board()
        .geometry()
        .neighborhood(plots[0], 12)
        .find(|&p| w.state().board().is_navigable_water(p))
        .unwrap();
    let ship = spawn_unit(&mut w, ROME, UnitKind::Infantry, water, None);
    w.edit_unit(ship, |u| u.embarked = true);
    history::snapshot(&mut w, ROME);
    let before = w
        .state()
        .players()
        .get(ROME)
        .unwrap()
        .land_military_strength;
    assert_eq!(before - baseline, 45 + 10);
    w.delay_unit_death(corps);
    w.delay_unit_death(ship);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = s.world_mut(&mut context);
    history::snapshot(&mut w, ROME);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(p.land_military_strength, before);
    let mut pass = p.unit_turn_end();
    while pass.next_instance(w.state()).is_some() {}
    w.finish_unit_turn(pass);
    history::snapshot(&mut w, ROME);
    assert_eq!(
        w.state()
            .players()
            .get(ROME)
            .unwrap()
            .land_military_strength,
        baseline
    );
}
