//! Same scout and stacked Builder as the phase4 clan movement control.
//! Check what a scout observes before forced relocation or removal.
use super::*;
use crate::state::{Board, Player};
use crate::{movement::placement, world::spawn_unit};
use c6_core::{CityId, ImprovementKind, PlotId, TribeId};
use c6_rules::{
    Terrain,
    barbarians::{ClanKind, TribeKind, TribeName},
};

fn verify_index(sim: &mut Simulator) {
    sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
}

struct Frontier {
    state: GameState,
    payer: PlayerId,
    trader: PlayerId,
    barb: PlayerId,
    city: CityId,
    at: PlotId,
    farm: PlotId,
    one: TribeId,
    two: TribeId,
    builder: UnitId,
    scout: UnitId,
}

fn frontier() -> Frontier {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(20, 12, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [payer, trader, barb] =
        [PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian].map(|kind| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                kind,
                240,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                i.chiefdom,
            ))
        });
    let at = PlotId::new(108);
    let farm = PlotId::new(105);
    let city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        payer,
        UnitId::NONE,
        PlotId::new(104),
        String::new(),
    );
    w.set_improvement(farm, i.farm);
    spawn_unit(r, &mut w, trader, i.trader, farm, None);
    w.set_clan_claim_counter(0);
    let [one, two] = [112, 117].map(|n| {
        let camp = PlotId::new(n);
        w.place_camp(camp, 1);
        w.start_tribe(
            camp,
            TribeName {
                kind: TribeKind::Clan(ClanKind::Hills),
                number: if n == 112 { 5 } else { 2 },
            },
        )
        .unwrap()
    });
    let builder = spawn_unit(r, &mut w, barb, i.builder, at, Some(two));
    let scout = spawn_unit(r, &mut w, barb, i.scout, PlotId::new(109), Some(one));
    let spyglass = r
        .promotions
        .iter()
        .find(|p| p.key == "spyglass")
        .unwrap()
        .kind;
    w.edit_unit(scout, |u| {
        u.promotions.insert(spyglass.index());
    });
    w.edit_tribe(one, |t| {
        t.scout = scout;
        t.bribes.push((payer, 20));
    });
    visibility::refresh_all(r, &mut w);
    Frontier {
        state: s,
        payer,
        trader,
        barb,
        city,
        at,
        farm,
        one,
        two,
        builder,
        scout,
    }
}

#[test]
fn a_departed_courier_throttles_the_next_clan_without_leaving_a_delivery_job() {
    let (r, i) = stock_rules();
    let Frontier {
        state: s,
        payer,
        trader,
        barb,
        city,
        at,
        farm,
        one,
        two,
        builder,
        scout,
    } = frontier();
    let mut context = crate::SimRuntime::setup();
    // A claim following the sight cannot change who was throttled or
    // redirect a messenger to a city the scout did not see.
    let mut transferred = s.clone();
    let mut w = transferred.world_mut(&mut context);
    let other_city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        trader,
        UnitId::NONE,
        PlotId::new(175),
        String::new(),
    );
    visibility::refresh_all(r, &mut w);
    let mut sim = Simulator::from_snapshot(transferred).with_runtime_verification(true);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.move_unit(scout, at);
    w.transfer_territory(other_city, farm);
    verify_index(&mut sim);
    assert_eq!(sim.state().raid_allowed_turn(payer), sim.state().turn() + 9);
    assert_eq!(sim.state().raid_allowed_turn(trader), 0);
    assert_eq!(sim.state().tribes()[one.index()].report.unwrap().city, city);

    for split in [false, true] {
        let mut sim = Simulator::from_snapshot(s.clone()).with_runtime_verification(true);
        placement::relocate(
            r,
            &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
            scout,
            at,
        );
        if split {
            verify_index(&mut sim);
            assert_eq!(sim.state().tribes()[one.index()].report.unwrap().city, city);
        }
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        w.transfer_unit(builder, trader);
        w.remove_unit(scout);
        verify_index(&mut sim);
        let t = &sim.state().tribes()[one.index()];
        assert!(t.report.is_none());
        assert_eq!(t.report_sequence, 1);
        assert_eq!(t.incite_targets, [(trader, 1), (payer, 1)]);
        assert_eq!(
            sim.state().tribes()[two.index()].incite_targets,
            [(trader, 1)]
        );
        let allowed = sim.state().turn() + 9;
        assert_eq!(sim.state().raid_allowed_turn(payer), allowed);
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        let replacement = spawn_unit(r, &mut w, barb, i.scout, PlotId::new(108), Some(two));
        w.edit_tribe(two, |t| t.scout = replacement);
        w.move_unit(replacement, PlotId::new(107));
        verify_index(&mut sim);
        assert!(sim.state().tribes()[two.index()].report.is_none());
        assert_eq!(sim.state().raid_allowed_turn(payer), allowed);
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        w.set_turn(allowed);
        w.move_unit(replacement, at);
        w.move_unit(replacement, PlotId::new(107));
        verify_index(&mut sim);
        let report = sim.state().tribes()[two.index()].report.unwrap();
        assert_eq!((report.city, report.owner), (city, payer));
    }
}

#[test]
fn only_improvements_present_on_reveal_trigger_a_report_even_when_pillaged() {
    let (_, i) = stock_rules();
    let Frontier {
        state,
        payer,
        barb,
        city,
        at,
        farm,
        one,
        scout,
        ..
    } = frontier();
    for split in [false, true] {
        for built in [false, true] {
            let mut sim = Simulator::from_snapshot(state.clone()).with_runtime_verification(true);
            let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
            w.set_improvement(farm, ImprovementKind::NONE);
            if built {
                w.set_improvement(farm, i.farm);
                w.set_improvement_pillaged(farm, true);
            }
            w.move_unit(scout, at);
            if split {
                verify_index(&mut sim);
            }
            let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
            // Lose sight before the site changes again.
            w.move_unit(scout, PlotId::new(109));
            w.set_improvement(farm, if built { ImprovementKind::NONE } else { i.farm });
            verify_index(&mut sim);
            let s = sim.state();
            let report = s.tribes()[one.index()].report;
            assert_eq!(report.map(|r| r.city), built.then_some(city));
            assert_eq!(
                s.raid_allowed_turn(payer),
                if built { s.turn() + 9 } else { 0 }
            );
            let p = s.players().get(barb).unwrap();
            assert!(!p.visible.contains(farm.index()));
            let memory = p.remembered[farm.index()];
            // A later construction also reaches the explored tile, without
            // triggering another scout report or revealing subsequent damage.
            assert_eq!(memory.improvement, i.farm);
            assert_eq!(memory.improvement_pillaged, built);
        }
    }
}

#[test]
fn building_under_continuous_observation_changes_memory_without_another_reveal() {
    let (_, i) = stock_rules();
    let Frontier {
        state,
        payer,
        barb,
        at,
        farm,
        one,
        scout,
        ..
    } = frontier();
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.set_improvement(farm, ImprovementKind::NONE);
    w.move_unit(scout, at);
    w.set_improvement(farm, i.farm);
    w.move_unit(scout, PlotId::new(109));
    w.set_improvement_pillaged(farm, true);
    verify_index(&mut sim);
    let s = sim.state();
    assert!(s.tribes()[one.index()].report.is_none());
    assert_eq!(s.raid_allowed_turn(payer), 0);
    let memory = s.players().get(barb).unwrap().remembered[farm.index()];
    assert_eq!(memory.improvement, i.farm);
    assert!(!memory.improvement_pillaged);
}

#[test]
fn arrivals_before_a_camp_or_its_first_tribe_receive_no_retroactive_credit() {
    let (r, i) = stock_rules();
    let Frontier { state, trader, .. } = frontier();
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let site = PlotId::new(170);
    let unit = spawn_unit(r, &mut w, trader, i.trader, PlotId::new(169), None);
    w.place_camp(site, 1);
    w.move_unit(unit, PlotId::new(171));
    let id = w
        .start_tribe(
            site,
            TribeName {
                kind: TribeKind::Clan(ClanKind::Open),
                number: 4,
            },
        )
        .unwrap();
    verify_index(&mut sim);
    assert!(sim.state().tribes()[id.index()].incite_targets.is_empty());
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    w.move_unit(unit, PlotId::new(169));
    verify_index(&mut sim);
    assert_eq!(
        sim.state().tribes()[id.index()].incite_targets,
        [(trader, 1)]
    );
}

#[test]
fn only_the_assigned_scout_reports_a_farm_seen_on_placement() {
    let (r, ids) = stock_rules();
    for assigned in [false, true] {
        let Frontier {
            state,
            barb,
            payer,
            city,
            farm,
            two,
            ..
        } = frontier();
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        assert!(
            !sim.state()
                .players()
                .get(barb)
                .unwrap()
                .visible
                .contains(farm.index())
        );
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        let unit =
            crate::world::fresh_unit(r, w.state(), barb, ids.scout, PlotId::new(107), Some(two));
        let scout = w.spawn_recruit(unit, assigned);
        w.edit_unit(scout, |u| {
            u.acted_this_turn = true;
            u.movement = c6_core::MovementPoints::ZERO;
        });
        if assigned {
            w.edit_tribe(two, |t| t.scout = scout);
        }
        verify_index(&mut sim);
        let s = sim.state();
        assert!(
            s.players()
                .get(barb)
                .unwrap()
                .visible
                .contains(farm.index())
        );
        let report = s.tribes()[two.index()].report;
        assert_eq!(report.map(|r| r.city), assigned.then_some(city));
        assert_eq!(
            s.raid_allowed_turn(payer),
            if assigned { s.turn() + 9 } else { 0 }
        );
    }
}
