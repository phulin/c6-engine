//! Same scout and stacked Builder as the scenarios_npcs clan movement control.
//! Check what a scout observes before forced relocation or removal.
use super::*;
use crate::state::Board;
use crate::{movement::placement, world::spawn_unit};
use c6_core::UnitKind;
use c6_core::{CityId, ImprovementKind, PlotId, TribeId};
use c6_rules::{
    Terrain,
    barbarians::{ClanKind, TribeKind, TribeName},
};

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
    let r = stock_rules();
    let mut s = GameState::new(
        Board::new(20, 12, false, Terrain::Grassland),
        crate::GameSettings {
            content: r.content,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [payer, trader, barb] = [PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian]
        .map(|kind| w.add_player(String::new(), kind, c6_core::GovernmentKind::Chiefdom));
    let at = PlotId::new(108);
    let farm = PlotId::new(105);
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        payer,
        UnitId::NONE,
        PlotId::new(104),
        String::new(),
    );
    w.set_improvement(farm, ImprovementKind::Farm);
    spawn_unit(&mut w, trader, UnitKind::Trader, farm, None);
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
    let builder = spawn_unit(&mut w, barb, UnitKind::Builder, at, Some(two));
    let scout = spawn_unit(&mut w, barb, UnitKind::Scout, PlotId::new(109), Some(one));
    let spyglass = r
        .promotions
        .iter()
        .find(|p| p.key == "spyglass")
        .unwrap()
        .kind;
    w.grant_unit_promotion(scout, spyglass.index());
    w.set_tribe_scout(one, scout);
    w.set_tribe_bribe(one, payer, 20);
    visibility::refresh_all(&mut w);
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
fn a_departed_courier_throttles_the_next_clan_and_its_job_expires_at_activation() {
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
        &mut w,
        trader,
        UnitId::NONE,
        PlotId::new(175),
        String::new(),
    );
    visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(transferred);
    let mut w = sim.world_mut();
    w.move_unit(scout, at);
    w.transfer_territory(other_city, farm);
    assert_eq!(sim.state().raid_allowed_turn(payer), sim.state().turn() + 9);
    assert_eq!(sim.state().raid_allowed_turn(trader), 0);
    assert_eq!(sim.state().tribes()[one.index()].report.unwrap().city, city);

    for split in [false, true] {
        let mut sim = Simulator::from_snapshot(s.clone());
        placement::relocate(&mut sim.world_mut(), scout, at);
        if split {
            assert_eq!(sim.state().tribes()[one.index()].report.unwrap().city, city);
        }
        let mut w = sim.world_mut();
        w.transfer_unit(builder, trader);
        w.remove_unit(scout);
        let t = &sim.state().tribes()[one.index()];
        assert!(t.scout.is_none());
        assert_eq!(t.report.unwrap().city, city);
        assert_eq!(t.report_sequence, 1);
        let args = (t.needed, t.scout_turns, t.military_count, t.military_turns);
        sim.world_mut()
            .set_tribe_recruitment_state(one, args.0, args.1, args.2, args.3, 0);
        let t = &sim.state().tribes()[one.index()];
        assert!(t.report.is_none());
        assert_eq!(t.incite_targets, [(trader, 1), (payer, 1)]);
        assert_eq!(
            sim.state().tribes()[two.index()].incite_targets,
            [(trader, 1)]
        );
        let allowed = sim.state().turn() + 9;
        assert_eq!(sim.state().raid_allowed_turn(payer), allowed);
        let mut w = sim.world_mut();
        let replacement = spawn_unit(&mut w, barb, UnitKind::Scout, PlotId::new(108), Some(two));
        w.set_tribe_scout(two, replacement);
        w.move_unit(replacement, PlotId::new(107));
        assert!(sim.state().tribes()[two.index()].report.is_none());
        assert_eq!(sim.state().raid_allowed_turn(payer), allowed);
        let mut w = sim.world_mut();
        w.set_turn(allowed);
        w.move_unit(replacement, at);
        w.move_unit(replacement, PlotId::new(107));
        let report = sim.state().tribes()[two.index()].report.unwrap();
        assert_eq!((report.city, report.owner), (city, payer));
    }
}

#[test]
fn only_improvements_present_on_reveal_trigger_a_report_even_when_pillaged() {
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
            let mut sim = Simulator::from_snapshot(state.clone());
            let mut w = sim.world_mut();
            w.set_improvement(farm, ImprovementKind::NONE);
            if built {
                w.set_improvement(farm, ImprovementKind::Farm);
                w.set_improvement_pillaged(farm, true);
            }
            w.move_unit(scout, at);
            if split {}
            let mut w = sim.world_mut();
            // Lose sight before the site changes again.
            w.move_unit(scout, PlotId::new(109));
            w.set_improvement(
                farm,
                if built {
                    ImprovementKind::NONE
                } else {
                    ImprovementKind::Farm
                },
            );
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
            assert_eq!(memory.improvement, ImprovementKind::Farm);
            assert_eq!(memory.improvement_pillaged, built);
        }
    }
}

#[test]
fn building_under_continuous_observation_changes_memory_without_another_reveal() {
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
    let mut sim = Simulator::from_snapshot(state);
    let mut w = sim.world_mut();
    w.set_improvement(farm, ImprovementKind::NONE);
    w.move_unit(scout, at);
    w.set_improvement(farm, ImprovementKind::Farm);
    w.move_unit(scout, PlotId::new(109));
    w.set_improvement_pillaged(farm, true);
    let s = sim.state();
    assert!(s.tribes()[one.index()].report.is_none());
    assert_eq!(s.raid_allowed_turn(payer), 0);
    let memory = s.players().get(barb).unwrap().remembered[farm.index()];
    assert_eq!(memory.improvement, ImprovementKind::Farm);
    assert!(!memory.improvement_pillaged);
}

#[test]
fn arrivals_before_a_camp_or_its_first_tribe_receive_no_retroactive_credit() {
    let Frontier { state, trader, .. } = frontier();
    let mut sim = Simulator::from_snapshot(state);
    let mut w = sim.world_mut();
    let site = PlotId::new(170);
    let unit = spawn_unit(&mut w, trader, UnitKind::Trader, PlotId::new(169), None);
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
    assert!(sim.state().tribes()[id.index()].incite_targets.is_empty());
    let mut w = sim.world_mut();
    w.move_unit(unit, PlotId::new(169));
    assert_eq!(
        sim.state().tribes()[id.index()].incite_targets,
        [(trader, 1)]
    );
}

#[test]
fn scouts_report_on_placement_before_role_assignment() {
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
        let mut sim = Simulator::from_snapshot(state);
        assert!(
            !sim.state()
                .players()
                .get(barb)
                .unwrap()
                .visible
                .contains(farm.index())
        );
        let mut w = sim.world_mut();
        let unit = crate::world::fresh_unit(
            w.state(),
            barb,
            UnitKind::Scout,
            PlotId::new(107),
            Some(two),
        );
        let scout = w.spawn_recruit(unit, assigned);
        w.set_unit_acted(scout, true);
        w.set_unit_movement(scout, c6_core::MovementPoints::ZERO);
        if assigned {
            w.set_tribe_scout(two, scout);
        }
        let s = sim.state();
        assert!(
            s.players()
                .get(barb)
                .unwrap()
                .visible
                .contains(farm.index())
        );
        let report = s.tribes()[two.index()].report;
        assert_eq!(report.map(|r| r.city), Some(city));
        assert_eq!(s.raid_allowed_turn(payer), s.turn() + 9);
    }
}

#[test]
fn automatic_incite_skips_self_and_targets_the_first_met_rival_without_a_draw() {
    use c6_rules::barbarians::ClanDeal;
    let Frontier {
        mut state,
        payer,
        trader,
        one,
        ..
    } = frontier();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(payer, trader);
    w.set_gold(payer, 50000);
    w.add_tribe_incite_target(one, payer);
    w.add_tribe_incite_target(one, trader);
    let rng = w.state().rng().gameplay;
    let plan = crate::world::barbarians::deals::prepare(
        w.state(),
        payer,
        PlotId::new(112),
        ClanDeal::Incite(PlayerId::NONE),
    )
    .unwrap();
    plan.apply(&mut w);
    assert_eq!(w.state().tribes()[one.index()].rampage_target, Some(trader));
    assert_eq!(w.state().rng().gameplay, rng);
}
