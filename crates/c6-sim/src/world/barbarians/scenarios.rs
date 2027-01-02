use super::{activate, combat_loss, recruitment::classify};
use crate::SimRuntime;
use crate::state::{Board, GameState, PlayerKind};
use c6_core::{GovernmentKind, ResourceKind, UnitKind};
use c6_core::{PlayerId, PlotId, TribeId, UnitId};
use c6_rules::{
    Feature, Terrain,
    barbarians::{TribeKind, TribeName},
    stock_rules,
};

pub(super) const BARB: PlayerId = PlayerId::new(0);
pub(super) const CAMP: PlotId = PlotId::new(105);
const ID: TribeId = TribeId::new(0);

pub(super) fn setup() -> GameState {
    setup_speed(c6_rules::GameSpeed::Standard)
}

fn setup_speed(speed: c6_rules::GameSpeed) -> GameState {
    let r = stock_rules();
    let mut s = GameState::new(
        Board::new(20, 12, false, Terrain::Grassland),
        crate::GameSettings {
            seed: 31,
            map_seed: 10,
            content: r.content,
            speed,
            ..Default::default()
        },
    );
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    for kind in [PlayerKind::Barbarian, PlayerKind::Major] {
        w.add_player(String::new(), kind, GovernmentKind::Chiefdom);
    }
    // Isolate recruitment from placement. No additional land is hidden.
    for i in 0..240 {
        w.set_plot_visible(PlayerId::new(1), c6_core::PlotId::new((i) as u32), true);
        w.set_plot_discovered(PlayerId::new(1), c6_core::PlotId::new((i) as u32), true);
    }
    w.place_camp(CAMP, 1);
    s
}

pub(super) fn run(s: &mut GameState, n: usize) {
    let mut runtime = SimRuntime::rebuild(s);
    for _ in 0..n {
        super::share_research(&mut s.world_mut(&mut runtime), BARB);
        activate(&mut s.world_mut(&mut runtime), BARB);
    }
}

#[test]
fn founding_next_to_an_occupied_outpost_recruits_before_dispersal() {
    let mut s = setup();
    run(&mut s, 1);
    let guard = s.tribes()[0].defender;
    let mut draws = s.rng().gameplay;
    draws.below(9);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let major = PlayerId::new(1);
    w.set_active_player(major);
    crate::lifecycle::create_city(&mut w, major, None, PlotId::new(106), "Rome".into());
    assert_eq!(s.board().owner(CAMP), Some(major));
    assert!(!s.board().has_camp(CAMP));
    assert_eq!(s.tribes().len(), 2);
    assert!(s.tribes().iter().all(|t| !t.alive && t.camp == CAMP));
    assert_ne!(s.tribes()[0].name, s.tribes()[1].name);
    assert_eq!(s.rng().gameplay, draws);
    assert_eq!(s.units().get(guard).unwrap().plot, CAMP);
    assert_eq!(s.units().iter().count(), 3);
    let scout = s.units().get(s.tribes()[1].scout).unwrap();
    assert_eq!(scout.tribe, Some(TribeId::new(1)));
    assert_ne!(scout.plot, CAMP);
    assert!(!scout.acted_this_turn);
}

#[test]
fn unguarded_outpost_grants_first_ring_sight_until_dispersal() {
    let mut s = setup();
    let mut log = crate::SimRuntime::live(&s);
    crate::visibility::refresh_all(&mut s.world_mut(&mut log));
    assert_eq!(s.board().improvement_owner(CAMP), Some(BARB));
    assert_eq!(s.board().owner(CAMP), None);
    let observer = s.players().get(BARB).unwrap();
    assert_eq!(observer.visible.iter_ones().count(), 7);
    assert!(observer.visible.contains(CAMP.index()));
    for plot in s.board().geometry().neighbors_raw(CAMP) {
        assert!(observer.visible.contains(plot.index()));
    }

    log.changes = Default::default();
    assert!(s.world_mut(&mut log).remove_camp(CAMP));
    assert_eq!(s.board().improvement_owner(CAMP), None);
    let observer = s.players().get(BARB).unwrap();
    assert_eq!(observer.visible.iter_ones().count(), 0);
    assert!(observer.discovered.contains(CAMP.index()));
}

#[test]
fn area_and_water_thresholds_take_priority_over_unowned_horses() {
    let r = stock_rules();
    let mut s = setup();
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let kind = |w: &crate::WorldMut<'_>| classify(w.state().board(), CAMP, r);
    w.set_resource(PlotId::new(109), ResourceKind::Horses);
    assert_eq!(kind(&w), TribeKind::Melee);
    w.set_resource(PlotId::new(108), ResourceKind::Horses);
    assert_eq!(kind(&w), TribeKind::Cavalry);
    let neighbors = w.state().board().geometry().neighbors_raw(CAMP);
    for p in &neighbors[..4] {
        w.set_terrain(*p, Terrain::Coast, false);
    }
    for i in 126..131 {
        w.set_terrain(PlotId::new(i), Terrain::Coast, false);
    }
    // The connected basin must contain at least 10 water plots.
    assert_eq!(kind(&w), TribeKind::Cavalry);
    w.set_terrain(PlotId::new(131), Terrain::Coast, false);
    w.set_terrain(PlotId::new(132), Terrain::Coast, false);
    assert_eq!(kind(&w), TribeKind::Naval);
    w.set_feature(neighbors[1], Feature::Ice);
    assert_eq!(kind(&w), TribeKind::Cavalry);
    w.set_feature(neighbors[1], Feature::None);
    for i in 0..240 {
        w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
    }
    for i in 100..114 {
        w.set_terrain(PlotId::new(i), Terrain::Grassland, false);
    }
    assert_eq!(kind(&w), TribeKind::Naval);
    w.set_terrain(PlotId::new(114), Terrain::Grassland, false);
    assert_eq!(kind(&w), TribeKind::Cavalry);
}

#[test]
fn speed_adjusts_first_military_spawn_after_tribe_initialization() {
    for (speed, interval) in c6_rules::GameSpeed::ALL
        .into_iter()
        .zip([7, 10, 15, 22, 45])
    {
        let mut s = setup_speed(speed);
        run(&mut s, interval - 1);
        assert_eq!(s.tribes()[0].military_count, 0);
        run(&mut s, 1);
        assert_eq!(
            (s.tribes()[0].military_count, s.tribes()[0].military_turns),
            (1, 0)
        );
    }
}

#[test]
fn defender_scout_and_reinforcements_share_the_live_occupancy_index() {
    let mut s = setup();
    let mut draws = s.rng().gameplay;
    // Sailing, Bronze Working and Shipbuilding each select a successor
    // before the first camp draws its name.
    for _ in 0..3 {
        draws.advance();
    }
    let name = draws.below(10) as u8 + 1;
    run(&mut s, 1);
    let t = s.tribes()[0].clone();
    assert_eq!(t.name.number, name);
    assert_eq!(s.rng().gameplay, draws);
    assert_eq!((t.military_turns, t.military_count, t.boldness), (1, 0, 2));
    let guard = s.units().get(t.defender).unwrap();
    assert_eq!(
        (guard.kind, guard.plot, guard.tribe),
        (UnitKind::Spearman, CAMP, Some(ID))
    );
    let scout = s.units().get(t.scout).unwrap();
    assert_eq!(
        (scout.kind, scout.plot),
        (UnitKind::Scout, PlotId::new(126))
    );
    for u in [guard, scout] {
        assert!(u.acted_this_turn);
        assert!(u.movement.is_zero());
        assert!(!u.movement_start.is_zero());
        assert_eq!(u.fortified_turns, 0);
    }
    run(&mut s, 13);
    assert_eq!(s.units().len(), 2);
    assert_eq!(s.rng().gameplay, draws);
    run(&mut s, 1);
    let kind = if draws.below(100) < 25 {
        UnitKind::Slinger
    } else {
        UnitKind::Warrior
    };
    let reinforcement = s.units().get(UnitId::new(2)).unwrap();
    assert_eq!(reinforcement.kind, kind);
    assert!(reinforcement.acted_this_turn);
    assert!(reinforcement.movement.is_zero());
    assert_eq!(s.rng().gameplay, draws);
    assert_eq!(s.units().len(), 3);
    assert_eq!(
        s.units().get(UnitId::new(2)).unwrap().plot,
        PlotId::new(104)
    );
    assert_eq!(s.tribes()[0].military_count, 1);
    let mut reloaded = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    run(&mut s, 75);
    run(&mut reloaded, 75);
    assert_eq!(s, reloaded);
    assert_eq!(s.units().len(), 7);
    assert_eq!(s.tribes()[0].military_count, 5);
    // The sixth interval resets the timer at capacity without a roll.
    for _ in 0..4 {
        draws.below(100);
    }
    assert_eq!(s.rng().gameplay, draws);
}

#[test]
fn scout_loss_requires_five_nonmilitary_activations() {
    let mut s = setup();
    run(&mut s, 12);
    let t = s.tribes()[0].clone();
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    combat_loss(&mut w, UnitId::NONE, t.scout);
    w.remove_unit(t.scout);
    assert_eq!(w.state().tribes()[0].boldness, 19);
    run(&mut s, 5);
    assert!(s.tribes()[0].scout.is_none());
    assert_eq!(s.tribes()[0].scout_turns, 4);
    run(&mut s, 1);
    assert_ne!(s.tribes()[0].scout, t.scout);
    assert!(s.tribes()[0].scout.is_some());
    assert_eq!(s.tribes()[0].military_count, 1);
}

#[test]
fn forced_naval_ranged_roll_and_cavalry_spawn_have_independent_clocks() {
    let mut s = setup();
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    for i in 120..140 {
        w.set_terrain(PlotId::new(i), Terrain::Coast, false);
    }
    w.start_tribe(
        CAMP,
        TribeName {
            kind: TribeKind::Naval,
            number: 2,
        },
    )
    .unwrap();
    let other = PlotId::new(54);
    w.place_camp(other, 1);
    w.set_resource(other, ResourceKind::Horses);
    run(&mut s, 10);
    let naval = s.tribes()[0].clone();
    let scout = s.units().get(naval.scout).unwrap();
    assert_eq!(scout.kind, UnitKind::Galley);
    assert_eq!(naval.military_count, 1);
    let ship = s
        .units()
        .iter()
        .find(|(id, u)| u.tribe == Some(ID) && *id != naval.scout)
        .unwrap()
        .1;
    assert_eq!(stock_rules().unit(ship.kind).key, "quadrireme");
    assert!(s.board().is_navigable_water(ship.plot));
    assert_eq!(s.tribes()[1].name.kind, TribeKind::Cavalry);
    run(&mut s, 14);
    assert_eq!(s.tribes()[1].military_count, 0);
    run(&mut s, 1);
    assert_eq!(s.tribes()[1].military_count, 1);
}

#[test]
fn blocked_spawns_reset_the_timer_and_retired_names_do_not_replace_unused_ones() {
    let mut s = setup();
    run(&mut s, 1);
    let first = s.tribes()[0].clone();
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    for p in w.state().board().geometry().neighbors_raw(CAMP) {
        w.set_terrain(p, Terrain::Mountain, false);
    }
    run(&mut s, 14);
    assert_eq!(
        (s.tribes()[0].military_count, s.tribes()[0].military_turns),
        (0, 0)
    );
    let mut w = s.world_mut(&mut log);
    w.remove_camp(CAMP);
    w.place_camp(PlotId::new(155), 1);
    run(&mut s, 1);
    assert!(!s.tribes()[0].alive);
    assert_eq!(s.tribes()[0].military_turns, 0);
    assert_eq!(s.tribes()[1].name.kind, first.name.kind);
    assert_ne!(s.tribes()[1].name, first.name);
    assert_eq!(s.units().get(first.defender).unwrap().tribe, Some(ID));
}

#[test]
fn civilians_join_the_capturing_tribe_on_both_entry_paths() {
    use crate::{combat, movement};
    for melee in [false, true] {
        let mut s = setup();
        run(&mut s, 1);
        let major = PlayerId::new(1);
        let p = PlotId::new(106);
        let mut log = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut log);
        w.set_war(BARB, major, true);
        w.set_plot_discovered(BARB, p, true);
        w.set_plot_visible(BARB, p, true);
        let unit =
            super::super::spawn_unit(&mut w, BARB, UnitKind::Warrior, PlotId::new(107), Some(ID));
        let captive = super::super::spawn_unit(&mut w, major, UnitKind::Builder, p, None);
        if melee {
            let plan = combat::prepare_unit_attack(&s, BARB, unit, c6_rules::AttackMode::Melee, p)
                .unwrap();
            combat::apply_unit_attack(&mut s.world_mut(&mut log), plan);
        } else {
            let plan = movement::prepare_step(&s, BARB, unit, p).unwrap();
            movement::apply_step(&mut s.world_mut(&mut log), plan);
        }
        assert!(s.units().get(captive).is_none());
        let captive = *s.players().get(BARB).unwrap().units.last().unwrap();
        assert_eq!(s.captured_from(captive), Some(major));
        let u = s.units().get(captive).unwrap();
        assert_eq!((u.owner, u.tribe), (BARB, Some(ID)));
        assert!(u.movement.is_zero());
        s.world_mut(&mut log).transfer_unit(captive, major);
        assert_eq!(s.units().get(captive).unwrap().tribe, None);
    }
}

#[test]
fn closing_the_route_only_disqualifies_an_unselected_messenger() {
    for selected in [false, true] {
        let mut s = setup();
        let mut runtime = SimRuntime::setup();
        let mut w = s.world_mut(&mut runtime);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        let scout = crate::world::spawn_unit(&mut w, BARB, UnitKind::Scout, PlotId::new(112), None);
        w.set_unit_tribe(scout, Some(id));
        w.set_tribe_scout(id, scout);
        w.set_tribe_report(
            id,
            Some(crate::state::ScoutReport {
                owner: PlayerId::new(1),
                city: c6_core::CityId::new(0),
                plot: PlotId::new(114),
                difficulty: c6_rules::Difficulty::Prince,
            }),
        );
        for i in 0..240 {
            let p = PlotId::new(i);
            w.set_plot_discovered(BARB, p, true);
            w.set_plot_visible(BARB, p, true);
        }
        if selected {
            w.start_scout_return(id);
            assert!(w.state().tribes()[id.index()].returning);
        }
        for y in 0..12 {
            w.set_terrain(PlotId::new(y * 20 + 8), Terrain::Mountain, false);
        }

        let t = &w.state().tribes()[id.index()];
        assert!(t.report.is_some());
        assert_eq!(t.returning, selected);
        let mut q = crate::movement::SpatialQueries::new(w.state(), BARB);
        assert_eq!(q.blocked_scout_report(scout), (!selected).then_some(id));
    }
}

fn reported(difficulty: c6_rules::Difficulty) -> GameState {
    reported_at_speed(difficulty, c6_rules::GameSpeed::Standard)
}

fn reported_at_speed(difficulty: c6_rules::Difficulty, speed: c6_rules::GameSpeed) -> GameState {
    let mut s = setup_speed(speed);
    run(&mut s, 1);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    w.set_tribe_boldness(ID, 10);
    w.reset_tribe_queue_check(ID);
    w.add_tribe_delivered_report(
        ID,
        crate::state::ScoutReport {
            owner: PlayerId::new(1),
            city: c6_core::CityId::new(0),
            plot: PlotId::new(10),
            difficulty,
        },
    );
    s
}

#[test]
fn a_raid_replaces_the_spawn_interval_at_the_current_game_speed() {
    use super::raids::{muster, recruit};
    let mut s = reported_at_speed(c6_rules::Difficulty::Prince, c6_rules::GameSpeed::Marathon);
    let (needed, members) = muster(&s, BARB, ID, &[]).unwrap();
    recruit(
        &mut s.world_mut(&mut crate::SimRuntime::setup()),
        ID,
        needed,
        members,
    );
    run(&mut s, 4);
    assert_eq!(s.tribes()[0].military_turns, 5);
    assert_eq!(s.units().len(), 2);
    run(&mut s, 1);
    assert_eq!(s.tribes()[0].military_turns, 0);
    assert_eq!(s.units().len(), 3);
}

#[test]
fn raid_orders_keep_elapsed_ticks_and_leave_the_ordinary_unit_count_alone() {
    use super::raids::{muster, recruit};
    use c6_rules::Difficulty::*;
    for (difficulty, required, interval) in [(Prince, [2, 1, 0, 0], 2), (Immortal, [3, 2, 0, 0], 1)]
    {
        let mut s = reported(difficulty);
        let mut log = crate::SimRuntime::setup();
        let (needed, members) = muster(&s, BARB, ID, &[]).unwrap();
        assert_eq!(needed, required);
        recruit(&mut s.world_mut(&mut log), ID, needed, members);
        assert!(muster(&s, BARB, ID, &[]).is_none());
        let mut recruits = Vec::new();
        for i in 0..required[0] + required[1] {
            run(&mut s, if i == 0 { 1 } else { interval });
            let t = &s.tribes()[0];
            assert_eq!((t.military_turns, t.military_count), (0, 0));
            let uid = UnitId::new(2 + u32::from(i));
            let unit = s.units().get(uid).unwrap();
            assert_eq!(
                unit.kind,
                if i < required[0] {
                    UnitKind::Warrior
                } else {
                    UnitKind::Slinger
                }
            );
            recruits.push(uid);
        }
        assert_eq!(s.tribes()[0].needed, [0; 4]);
        let turn = s.turn();
        s.world_mut(&mut log).set_turn(turn + 10);
        // This fixture ticks only the camp. Restore the earlier recruits as
        // unit activation would, leaving the final spawn processed.
        let (&last, previous) = recruits.split_last().unwrap();
        let mut w = s.world_mut(&mut log);
        for &id in previous {
            w.set_unit_acted(id, false);
        }
        assert!(muster(w.state(), BARB, ID, previous).is_some());
        assert!(muster(w.state(), BARB, ID, &recruits).is_none());
        w.set_unit_acted(last, false);
        let (needed, members) = muster(&s, BARB, ID, &recruits).unwrap();
        assert_eq!(needed, [0; 4]);
        recruit(&mut s.world_mut(&mut log), ID, needed, members);
        assert!(s.tribes()[0].muster.is_none());
    }
}

#[test]
fn blocked_spawn_consumes_a_request_and_timeout_restores_the_normal_interval() {
    use super::raids::recruit;
    let mut s = reported(c6_rules::Difficulty::Prince);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    for p in w.state().board().geometry().neighbors_raw(CAMP) {
        w.set_terrain(p, Terrain::Mountain, false);
    }
    let start = w.state().turn();
    let speed = w.state().game_speed();
    assert_eq!(w.state().tribes()[0].recruitment(speed).0, 15);
    recruit(&mut w, ID, [2, 1, 0, 0], Vec::new());
    assert_eq!(w.state().tribes()[0].recruitment(speed).0, 2);
    run(&mut s, 1);
    assert_eq!(s.units().len(), 2);
    assert_eq!(s.tribes()[0].needed, [1, 1, 0, 0]);
    for elapsed in [9, 10] {
        let mut w = s.world_mut(&mut log);
        w.set_turn(start + elapsed);
        recruit(&mut w, ID, [2, 1, 0, 0], Vec::new());
        assert_eq!(w.state().tribes()[0].muster.is_some(), elapsed < 10);
        assert_eq!(
            w.state().tribes()[0].recruitment(speed).0,
            if elapsed < 10 { 2 } else { 15 }
        );
    }
    run(&mut s, 14);
    assert_eq!(s.tribes()[0].needed, [2, 1, 0, 0]);
    run(&mut s, 1);
    assert_eq!(s.tribes()[0].needed, [1, 1, 0, 0]);
}

#[test]
fn opening_computer_handicap_affects_scout_throttle_but_initial_report_uses_prince() {
    use c6_rules::Difficulty::*;
    let mut s = setup();
    run(&mut s, 1);
    let owner = PlayerId::new(1);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    w.set_computer_difficulty(owner, Some(Emperor));
    let target = PlotId::new(153);
    let settler = crate::world::spawn_unit(&mut w, owner, UnitKind::Settler, target, None);
    crate::lifecycle::apply_found_city(&mut w, owner, settler, target, "City".into());
    super::raids::sighting(&mut w, ID, UnitId::NONE, target, owner);
    let s = w.state();
    assert_eq!(s.raid_allowed_turn(owner), s.turn() + 3);
    assert_eq!(s.tribes()[0].report.unwrap().difficulty, Prince);
}

#[test]
fn scout_delivery_and_raid_return_refresh_the_current_target_handicap() {
    use c6_rules::Difficulty::*;
    let mut s = setup();
    run(&mut s, 1);
    let owner = PlayerId::new(1);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    w.set_computer_difficulty(owner, Some(Deity));
    let plot = PlotId::new(153);
    let settler = crate::world::spawn_unit(&mut w, owner, UnitKind::Settler, plot, None);
    let city = crate::lifecycle::apply_found_city(&mut w, owner, settler, plot, "City".into());
    w.set_tribe_report(
        ID,
        Some(crate::state::ScoutReport {
            city,
            plot,
            owner,
            difficulty: Prince,
        }),
    );
    super::raids::deliver(&mut w, ID);
    let target = w.state().tribes()[0].delivered[0];
    assert_eq!(target.difficulty, Deity);
    w.clear_tribe_delivered_reports(ID);
    let defender = w.state().tribes()[ID.index()].defender;
    w.launch_tribe_expedition(ID, target, false, vec![defender], Default::default());
    w.set_human_difficulty(owner, Some(Chieftain));
    super::raids::return_raid(&mut w, ID);
    assert_eq!(w.state().tribes()[0].raided[0].difficulty, Chieftain);
}

#[test]
fn recruits_ignore_special_layers_but_respect_wonders_and_live_primary_positions() {
    let mut s = setup();
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let major = PlayerId::new(1);
    let scout_plot = PlotId::new(126);
    for kind in [UnitKind::Trader, UnitKind::Spy, UnitKind::Missionary] {
        crate::world::spawn_unit(&mut w, major, kind, CAMP, None);
    }
    w.complete_wonder(
        c6_core::WonderKind::new(0),
        c6_core::CityId::NONE,
        scout_plot,
    );
    run(&mut s, 1);
    let tribe = &s.tribes()[0];
    assert_eq!(s.units().get(tribe.defender).unwrap().plot, CAMP);
    assert_eq!(s.units().get(tribe.scout).unwrap().plot, PlotId::new(104));

    let mut s = setup();
    let mut w = s.world_mut(&mut log);
    let fighter = crate::world::spawn_unit(&mut w, major, UnitKind::Fighter, CAMP, None);
    w.base_aircraft(fighter, crate::state::air::Base::Airstrip(CAMP));
    w.patrol(fighter, Some(scout_plot));
    let other = PlotId::new(104);
    crate::world::spawn_unit(&mut w, major, UnitKind::Builder, other, None);
    run(&mut s, 1);
    let tribe = &s.tribes()[0];
    assert_eq!(s.units().get(tribe.defender).unwrap().plot, CAMP);
    let scout = s.units().get(tribe.scout).unwrap().plot;
    assert!(![CAMP, scout_plot, other].contains(&scout));
    s.world_mut(&mut log).remove_camp(CAMP);
    assert_eq!(s.tribes()[0].rampage_target, None);
    let mut w = s.world_mut(&mut log);
    w.place_camp(scout_plot, 2);
    let patrol_tribe = w
        .start_tribe(
            scout_plot,
            TribeName {
                kind: TribeKind::Melee,
                number: 2,
            },
        )
        .unwrap();
    w.remove_camp(scout_plot);
    assert_eq!(s.tribes()[patrol_tribe.index()].rampage_target, Some(major));
}

#[test]
fn a_blocked_naval_spawn_uses_only_revealed_alternatives_within_two_hexes() {
    let mut s = setup();
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let ocean = PlotId::new(126);
    let coast = PlotId::new(128);
    let distant = PlotId::new(129);
    w.set_terrain(ocean, Terrain::Ocean, false);
    w.set_terrain(coast, Terrain::Coast, false);
    w.set_terrain(distant, Terrain::Coast, false);
    w.start_tribe(
        CAMP,
        TribeName {
            kind: TribeKind::Naval,
            number: 2,
        },
    )
    .unwrap();
    w.set_plot_discovered(BARB, distant, true);
    w.set_tribe_military_turns(ID, 9);
    w.set_tribe_scout_turns(ID, 0);
    run(&mut s, 1);
    assert_eq!(s.units().len(), 0);
    let mut w = s.world_mut(&mut log);
    w.set_tribe_military_turns(ID, 9);
    w.set_plot_discovered(BARB, coast, true);
    run(&mut s, 1);
    assert_eq!(s.units().len(), 1);
    assert_eq!(s.units().iter().next().unwrap().1.plot, coast);
}

#[test]
fn notices_only_update_camp_knowledge_for_living_majors_who_revealed_the_site() {
    use crate::state::RememberedPlot;
    let mut s = setup();
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    w.remove_camp(CAMP);
    let major = PlayerId::new(1);
    let old = RememberedPlot {
        terrain: Terrain::Desert,
        feature: Feature::Oasis,
        navigation: RememberedPlot::DISTRICT_ACTIVE | RememberedPlot::NO_GARRISON | 0xace,
        ..Default::default()
    };
    let mut add = |kind| w.add_player(String::new(), kind, GovernmentKind::Chiefdom);
    let unknowing = add(PlayerKind::Major);
    let dead = add(PlayerKind::Major);
    let minor = add(PlayerKind::CityState);
    let free = add(PlayerKind::FreeCities);
    w.set_alive(dead, false);
    for id in [major, dead, minor, free, BARB] {
        w.clear_visible(id);
        for i in 0..240 {
            w.set_plot_discovered(id, c6_core::PlotId::new((i) as u32), true);
        }
        w.fill_remembered(id, old);
    }
    super::share_research(&mut s.world_mut(&mut log), BARB);
    activate(&mut s.world_mut(&mut log), BARB);
    assert_eq!(s.camps().len(), 1);
    let plot = s.camps()[0].plot;
    let recipient = s.players().get(major).unwrap();
    assert!(!recipient.visible.contains(plot.index()));
    let notified = RememberedPlot {
        navigation: old.navigation | RememberedPlot::BARBARIAN_CAMP,
        ..old
    };
    assert_eq!(recipient.remembered[plot.index()], notified);
    for id in [dead, minor, free, BARB] {
        assert_eq!(s.players().get(id).unwrap().remembered[plot.index()], old);
    }
    assert!(
        !s.players()
            .get(unknowing)
            .unwrap()
            .discovered
            .contains(plot.index())
    );
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert!(crate::visibility::snapshot_plot_for_player(&s, major, plot).has_camp());
    let mut w = s.world_mut(&mut log);
    w.remove_camp(plot);
    let mut mask = c6_core::BitMask64::default();
    mask.insert(major.index());
    crate::visibility::refresh_memory(&mut w, mask, &[plot]);
    assert_eq!(
        w.state().players().get(major).unwrap().remembered[plot.index()],
        notified
    );
    w.set_plot_visible(major, plot, true);
    crate::visibility::refresh_memory(&mut w, mask, &[plot]);
    let current = w.state().players().get(major).unwrap().remembered[plot.index()];
    assert!(!current.has_camp());
    assert_eq!(current.terrain, Terrain::Grassland);
}

#[test]
fn missing_queued_cities_wait_for_boldness_then_consume_one_lookup_per_activation() {
    use crate::state::ScoutReport;
    use c6_core::CityId;
    let mut s = setup();
    run(&mut s, 1);
    let lost = ScoutReport {
        owner: PlayerId::new(1),
        city: CityId::NONE,
        plot: PlotId::new(18),
        difficulty: c6_rules::Difficulty::Prince,
    };
    let live = ScoutReport {
        city: CityId::new(7),
        ..lost
    };
    let mut log = crate::SimRuntime::setup();
    {
        let mut w = s.world_mut(&mut log);
        w.set_tribe_boldness(ID, 21);
        for report in [lost, lost] {
            w.add_tribe_raid_report(ID, report);
        }
        for report in [live, lost] {
            w.add_tribe_delivered_report(ID, report);
        }
    }
    for (turn, assaults, raids) in [(2, 2, 2), (3, 1, 2), (4, 0, 2), (5, 0, 1), (6, 0, 0)] {
        s.world_mut(&mut log).set_turn(turn);
        run(&mut s, 1);
        let t = &s.tribes()[0];
        assert_eq!((t.raided.len(), t.delivered.len()), (assaults, raids));
        assert_eq!(t.raid_target(turn), (turn == 6).then_some(live));
    }
}

#[test]
fn activation_reserves_a_target_and_refreshes_difficulty_before_recruitment() {
    use c6_rules::Difficulty::*;
    let mut s = reported(Prince);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    w.set_computer_difficulty(PlayerId::new(1), Some(Deity));
    w.set_tribe_raid_score(ID, 15);
    run(&mut s, 1);
    let t = &s.tribes()[0];
    assert!(t.delivered.is_empty());
    assert_eq!(t.raid_score, 0);
    assert_eq!(t.muster.unwrap().target.difficulty, Deity);
    let slot = t.expedition_sequence;
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    {
        let mut w = s.world_mut(&mut log);
        w.set_tribe_boldness(ID, 0);
        w.change_tribe_raid_score(ID, 5);
    }
    let (needed, members) = super::raids::muster(&s, BARB, ID, &[]).unwrap();
    assert_eq!(needed, [3, 2, 0, 0]);
    super::raids::recruit(&mut s.world_mut(&mut log), ID, needed, members);
    let t = &s.tribes()[0];
    assert_eq!((t.expedition_sequence, t.raid_score), (slot, 5));
}

#[test]
fn activation_pops_only_an_invalid_opposite_component_while_a_tree_is_busy() {
    for assault in [false, true] {
        let mut s = reported(c6_rules::Difficulty::Prince);
        let mut log = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut log);
        w.set_tribe_boldness(ID, 30);
        let target = w.pop_tribe_delivered_report(ID).unwrap();
        let invalid = crate::state::ScoutReport {
            city: c6_core::CityId::NONE,
            ..target
        };
        for report in [target, invalid] {
            w.add_tribe_delivered_report(ID, report);
            w.add_tribe_raid_report(ID, report);
        }
        w.begin_tribe_muster(ID, target, 1, assault);
        for turn in [2, 3] {
            s.world_mut(&mut log).set_turn(turn);
            run(&mut s, 1);
            let t = &s.tribes()[0];
            assert_eq!(t.muster.unwrap().assault, assault);
            assert_eq!(t.raided.len(), if assault { 2 } else { 1 });
            assert_eq!(t.delivered.len(), if assault { 1 } else { 2 });
        }
    }
}

#[test]
fn combat_boldness_cannot_reopen_an_activation_lookup() {
    let mut s = reported(c6_rules::Difficulty::Prince);
    let mut log = crate::SimRuntime::setup();
    s.world_mut(&mut log).set_tribe_boldness(ID, 7);
    run(&mut s, 1);
    s.world_mut(&mut log).change_tribe_boldness(ID, 15);
    assert!(s.tribes()[0].raid_target(s.turn()).is_none());
    let turn = s.turn() + 1;
    s.world_mut(&mut log).set_turn(turn);
    run(&mut s, 1);
    assert_eq!(s.tribes()[0].muster.unwrap().started, turn);
}

#[test]
fn skipped_controller_does_not_start_the_spawn_change_or_recruitment_limiter() {
    let mut s = reported(c6_rules::Difficulty::Prince);
    let mut log = crate::SimRuntime::setup();
    run(&mut s, 1);
    let turn = s.turn() + 12;
    s.world_mut(&mut log).set_turn(turn);
    run(&mut s, 1);
    assert_eq!(s.tribes()[0].military_turns, 3);
    let mut w = s.world_mut(&mut log);
    super::raids::recruit(&mut w, ID, [2, 1, 0, 0], vec![]);
    assert_eq!(w.state().tribes()[0].muster.unwrap().started, turn);
    w.set_turn(turn + 1);
    run(&mut s, 1);
    assert_eq!(s.tribes()[0].needed, [1, 1, 0, 0]);
}

#[test]
fn dispersed_courier_notifies_once_and_cannot_restart_a_closed_controller() {
    for busy in [false, true] {
        let mut s = setup();
        run(&mut s, 1);
        let mut log = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut log);
        let owner = PlayerId::new(1);
        let plot = PlotId::new(153);
        let settler = crate::world::spawn_unit(&mut w, owner, UnitKind::Settler, plot, None);
        let city = crate::lifecycle::apply_found_city(&mut w, owner, settler, plot, "City".into());
        let turn = w.state().turn();
        w.set_tribe_boldness(ID, 20);
        w.set_tribe_last_recruit(ID, busy.then_some(turn));
        w.set_tribe_report(
            ID,
            Some(crate::state::ScoutReport {
                city,
                owner,
                plot,
                difficulty: c6_rules::Difficulty::Prince,
            }),
        );
        let scout = w.state().tribes()[0].scout;
        w.remove_camp(CAMP);
        w.set_turn(turn + 1);
        assert_eq!(super::raids::delivery(w.state(), BARB, scout), Some(ID));
        super::raids::deliver(&mut w, ID);
        w.set_turn(turn + 2);
        let t = &w.state().tribes()[0];
        assert!(!t.can_report());
        assert_eq!(t.delivered.len(), usize::from(busy));
        assert_eq!(t.muster.is_some(), !busy);
        assert_eq!(super::raids::delivery(w.state(), BARB, scout), None);
    }
}

#[test]
fn a_second_assault_must_still_reach_the_razed_city() {
    let mut s = reported(c6_rules::Difficulty::Prince);
    let mut runtime = SimRuntime::setup();
    let mut w = s.world_mut(&mut runtime);
    let mut target = w.state().tribes()[0].delivered[0];
    target.plot = PlotId::new(153);
    for p in [PlotId::new(152), target.plot] {
        w.set_plot_discovered(BARB, p, true);
        w.set_plot_visible(BARB, p, true);
    }
    let fighter =
        crate::world::spawn_unit(&mut w, BARB, UnitKind::Warrior, PlotId::new(152), Some(ID));
    w.clear_tribe_delivered_reports(ID);
    w.launch_tribe_expedition(
        ID,
        target,
        true,
        vec![fighter],
        crate::state::ExpeditionProgress::AtTarget { since: 1 },
    );
    let first = crate::world::spawn_unit(&mut w, BARB, UnitKind::Warrior, target.plot, None);
    super::raids::activate_queue(&mut w, ID);
    assert!(w.state().tribes()[0].expedition.is_some());
    w.move_unit(first, PlotId::new(154));
    w.set_turn(w.state().turn() + 1);
    let mut q = crate::movement::SpatialQueries::new(w.state(), BARB);
    assert!(q.planner_can_reach(fighter, target.plot, 1, 0, true));
    super::raids::activate_queue(&mut w, ID);
    assert!(w.state().tribes()[0].expedition.is_none());
}
