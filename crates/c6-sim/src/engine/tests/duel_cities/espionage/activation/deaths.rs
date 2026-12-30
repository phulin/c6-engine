//! Default Duel. Slot numbers are local cursors, never entity IDs.
use super::*;
use crate::state::UnitInstance::{self, Spy, Unit};
use crate::{BuilderAction, CombatOrder, UnitOrder};
use c6_core::{PlotId, ResourceKind};
use c6_rules::{Feature, MilitaryFormation, Terrain};

fn slot(s: &GameState, owner: PlayerId, member: UnitInstance) -> usize {
    let p = s.players().get(owner).unwrap();
    let mut cursor = 0;
    while let Some((i, current)) = p.next_unit_instance(cursor) {
        if current == member {
            return i;
        }
        cursor = i + 1;
    }
    panic!("missing {member:?}");
}

fn center(s: &GameState, owner: PlayerId) -> PlotId {
    s.cities().get(capital(s, owner)).unwrap().plot
}

fn ring(s: &GameState, owner: PlayerId) -> Vec<PlotId> {
    let city = s.cities().get(capital(s, owner)).unwrap();
    city.territory
        .iter()
        .copied()
        .filter(|&plot| {
            plot != city.plot
                && s.board().is_passable_land(plot)
                && s.board().natural_wonder(plot).is_none()
                && !s.units().iter().any(|(_, u)| u.plot == plot)
        })
        .collect()
}

/// Observe a branch's next local allocation without changing its live world.
fn allocations(s: &GameState, owner: PlayerId, n: usize) -> Vec<usize> {
    let mut branch = loaded(s).snapshot();
    let (r, i) = stock_rules();
    let plot = center(s, owner);
    let mut context = crate::SimRuntime::setup();
    let mut w = branch.world_mut(&mut context);
    (0..n)
        .map(|_| {
            let id = spawn_unit(r, &mut w, owner, i.scout, plot, None);
            slot(w.state(), owner, Unit(id))
        })
        .collect()
}

fn issue(sim: &mut Simulator, command: Command) -> Vec<GameEvent> {
    let owner = sim.state().active_player();
    let mut other = loaded(sim.state());
    let report = sim.execute(owner, command.clone()).unwrap();
    assert_eq!(other.execute(owner, command).unwrap(), report);
    assert_eq!(sim.state(), other.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    report.events
}

#[test]
fn upgrade_uses_an_immediate_delete_but_never_either_source_slot() {
    let (r, i) = stock_rules();
    for actor in [ROME, CHINA] {
        let mut s = duel();
        let sites = ring(&s, actor);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_active_player(actor);
        w.player_mut(actor).unwrap().insert_tech(i.archery);
        w.player_mut(actor).unwrap().set_gold(100000);
        let free = spawn_unit(r, &mut w, actor, i.scout, sites[0], None);
        let source = spawn_unit(r, &mut w, actor, i.slinger, sites[1], None);
        recruit(&mut w, actor);
        let second = spawn_unit(r, &mut w, actor, i.slinger, sites[2], None);
        let free_slot = slot(w.state(), actor, Unit(free));
        let last = slot(w.state(), actor, Unit(second));
        let mut sim = loaded(w.state());
        issue(&mut sim, Command::Unit(UnitOrder::Delete { unit: free }));
        for (unit, expected) in [(source, free_slot), (second, last + 1)] {
            let command = Command::Unit(UnitOrder::UpgradeUnit { unit });
            let events = issue(&mut sim, command.clone());
            let new = events
                .iter()
                .find_map(|e| match *e {
                    GameEvent::UnitUpgraded {
                        previous,
                        replacement,
                    } if previous == unit => Some(replacement),
                    _ => None,
                })
                .unwrap();
            assert!(sim.validate(actor, &command).is_err());
            assert!(sim.state().units().get(unit).is_none());
            assert_eq!(sim.state().units().get(new).unwrap().kind, i.archer);
            assert_eq!(slot(sim.state(), actor, Unit(new)), expected);
        }
        assert_eq!(slot(sim.state(), actor, Spy(0)), last - 1);
        assert_eq!(allocations(sim.state(), actor, 1), [last + 2]);
    }
}

#[test]
fn merge_charge_and_departure_release_in_reverse_slot_order_after_wrap() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let sites = ring(&s, ROME);
    let home = center(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let target = contact(&mut w, CHINA);
    let civic = r
        .civics
        .iter()
        .find(|c| c.unlocks_formation == Some(MilitaryFormation::Corps))
        .unwrap()
        .kind;
    w.player_mut(ROME).unwrap().insert_civic(civic);
    w.player_mut(ROME).unwrap().insert_tech(i.mining);
    w.set_feature(sites[0], Feature::Woods);
    w.set_resource(sites[0], ResourceKind::NONE);
    let builder = spawn_unit(r, &mut w, ROME, i.builder, sites[0], None);
    w.edit_unit(builder, |u| u.charges = 1);
    let primary = spawn_unit(r, &mut w, ROME, i.warrior, home, None);
    recruit(&mut w, ROME);
    let reinforcement = spawn_unit(r, &mut w, ROME, i.warrior, sites[1], None);
    let vacancies =
        [Unit(reinforcement), Spy(0), Unit(builder)].map(|entry| slot(w.state(), ROME, entry));
    let mut sim = loaded(w.state());
    issue(
        &mut sim,
        Command::Unit(UnitOrder::MergeUnits {
            primary,
            reinforcement,
        }),
    );
    issue(
        &mut sim,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: BuilderAction::RemoveFeature,
        }),
    );
    issue(&mut sim, dispatch(0, target));
    let p = sim.state().players().get(ROME).unwrap();
    assert_eq!(p.off_map_spies(), [0]);
    assert!(
        !p.unit_instances()
            .any(|m| [Unit(reinforcement), Spy(0), Unit(builder)].contains(&m))
    );
    assert_eq!(
        sim.state().units().get(primary).unwrap().formation,
        MilitaryFormation::Corps
    );
    assert_eq!(allocations(sim.state(), ROME, 1), [vacancies[0] + 1]);
    let (next, _) = activate(sim.snapshot(), ROME);
    assert_eq!(allocations(next.state(), ROME, 3), vacancies);
}

#[test]
fn lethal_melee_and_capture_remove_both_occupants_before_the_losers_activation() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let home = center(&s, ROME);
    let site = ring(&s, ROME)[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_terrain(site, Terrain::Grassland, false);
    w.set_feature(site, Feature::None);
    w.set_war(ROME, CHINA, true);
    let guard = spawn_unit(r, &mut w, CHINA, i.warrior, site, None);
    w.edit_unit(guard, |u| u.hp = 1);
    let worker = spawn_unit(r, &mut w, CHINA, i.builder, site, None);
    w.link_escort(guard, worker);
    let attacker = spawn_unit(r, &mut w, ROME, i.warrior, home, None);
    let lost = [worker, guard].map(|id| slot(w.state(), CHINA, Unit(id)));
    let expected = allocations(w.state(), ROME, 1);
    visibility::refresh_all(r, &mut w);
    let mut sim = loaded(w.state());
    issue(
        &mut sim,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Melee,
            plot: site,
        }),
    );
    let s = sim.state();
    for id in [guard, worker] {
        assert!(s.units().get(id).is_none());
        assert!(!sim.runtime().units_at(site).any(|u| u == id));
    }
    let captive = s
        .players()
        .get(ROME)
        .unwrap()
        .units_in_slot_order()
        .find(|&id| s.captured_from(id) == Some(CHINA))
        .unwrap();
    assert_eq!(slot(s, ROME, Unit(captive)), expected[0]);
    let (sim, _) = activate(sim.snapshot(), CHINA);
    assert_eq!(allocations(sim.state(), CHINA, 1), [lost[0] + 1]);
    let (sim, _) = activate(sim.snapshot(), ROME);
    assert_eq!(allocations(sim.state(), CHINA, 2), lost);
}

#[test]
fn radiation_death_during_the_sweep_survives_as_a_reserved_slot_for_one_round() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let site = ring(&s, CHINA)[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let victim = spawn_unit(r, &mut w, CHINA, i.warrior, site, None);
    w.edit_unit(victim, |u| u.hp = 50);
    w.set_fallout(site, 1);
    let lost = slot(w.state(), CHINA, Unit(victim));
    let city = capital(w.state(), CHINA);
    w.edit_city(city, |c| c.hp = 110);
    w.player_mut(CHINA)
        .unwrap()
        .set_policy_unlocked_this_turn(true);
    let (sim, _) = activate(s, CHINA);
    assert_eq!(sim.state().units().get(victim).unwrap().hp, 50);
    assert_eq!(sim.state().cities().get(city).unwrap().hp, 110);
    assert!(
        sim.state()
            .players()
            .get(CHINA)
            .unwrap()
            .policy_unlocked_this_turn
    );
    let (sim, _) = activate(sim.snapshot(), ROME);
    assert!(sim.state().units().get(victim).is_none());
    assert_eq!(sim.state().cities().get(city).unwrap().hp, 130);
    assert!(
        !sim.state()
            .players()
            .get(CHINA)
            .unwrap()
            .policy_unlocked_this_turn
    );
    assert_ne!(allocations(sim.state(), CHINA, 1), [lost]);
    let (sim, _) = activate(sim.snapshot(), ROME);
    assert_eq!(allocations(sim.state(), CHINA, 1), [lost]);
}

#[test]
fn repeated_deficit_rescans_can_choose_the_same_delayed_unit() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let sites = ring(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let first = spawn_unit(r, &mut w, CHINA, i.archer, sites[0], None);
    let second = spawn_unit(r, &mut w, CHINA, i.archer, sites[1], None);
    w.player_mut(CHINA).unwrap().set_gold(-5000);
    let (sim, events) = activate(s, CHINA);
    let losses = events
        .iter()
        .filter_map(|e| match *e {
            GameEvent::UnitDisbanded {
                player: CHINA,
                unit,
            } => Some(unit),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(losses, [first]);
    assert!(sim.state().units().get(second).is_some());
    let mut state = loaded(sim.state()).snapshot();
    let mut w = state.world_mut(&mut context);
    economy::treasury::settle(r, &mut w, CHINA, -3000, 0, &mut vec![]);
    assert!(w.state().units().get(second).is_some());
    let (sim, _) = activate(state, ROME);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    economy::treasury::settle(r, &mut w, CHINA, -3000, 0, &mut vec![]);
    assert!(w.state().units().get(second).is_none());
}

#[test]
fn insolvency_considers_spies_at_their_live_or_departed_local_slot() {
    let (r, i) = stock_rules();
    for travel in [false, true] {
        let mut state = duel();
        let site = ring(&state, CHINA)[0];
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let target = capital(w.state(), ROME);
        let plot = center(w.state(), ROME);
        w.set_met(CHINA, ROME);
        visibility::reveal_capital(r, &mut w, CHINA, plot);
        recruit(&mut w, CHINA);
        let archer = spawn_unit(r, &mut w, CHINA, i.archer, site, None);
        w.set_active_player(CHINA);
        let mut sim = loaded(w.state());
        if travel {
            issue(&mut sim, dispatch(0, target));
        }
        let mut s = sim.snapshot();
        s.world_mut(&mut context)
            .player_mut(CHINA)
            .unwrap()
            .set_gold(-5000);
        let (sim, events) = activate(s, CHINA);
        assert_eq!(
            events.contains(&GameEvent::SpyDisbanded {
                player: CHINA,
                spy: 0
            }),
            !travel
        );
        let p = sim.state().players().get(CHINA).unwrap();
        assert_eq!(p.espionage.spies[0].is_some(), travel);
        assert!(sim.state().units().get(archer).is_some());
    }
}

#[test]
fn agent_exposure_uses_the_post_and_releases_the_slot_only_after_the_following_sweep() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    recruit(&mut w, CHINA);
    let site = center(w.state(), CHINA);
    let lost = slot(w.state(), CHINA, Spy(0));
    w.set_fallout(site, 3);
    w.player_mut(CHINA).unwrap().set_gold(100_000);
    let (first, _) = activate(state, ROME);
    assert_eq!(agent(first.state(), CHINA, 0).damage, 50);
    let (second, _) = activate(first.snapshot(), ROME);
    assert!(second.state().players().get(CHINA).unwrap().espionage.spies[0].is_none());
    assert_ne!(allocations(second.state(), CHINA, 1), [lost]);
    let (third, _) = activate(second.snapshot(), ROME);
    assert_eq!(allocations(third.state(), CHINA, 1), [lost]);
}

#[test]
fn home_agent_recovers_after_decay_and_travel_drops_wounds() {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    recruit(&mut w, ROME);
    let city = contact(&mut w, CHINA);
    let site = center(w.state(), ROME);
    w.set_fallout(site, 1);
    w.player_mut(ROME).unwrap().set_gold(100_000);
    let (first, _) = activate(state, ROME);
    assert_eq!(agent(first.state(), ROME, 0).damage, 50);
    let (mut second, _) = activate(first.snapshot(), ROME);
    assert_eq!(agent(second.state(), ROME, 0).damage, 30);
    issue(&mut second, dispatch(0, city));
    let traveling = agent(second.state(), ROME, 0);
    assert!(!traveling.on_map());
    assert_eq!(traveling.damage, 0);
}
