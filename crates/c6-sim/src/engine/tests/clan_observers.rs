//! Same scout and stacked Builder as the phase4 clan movement control.
//! Here publication can be deferred across forced relocation and removal.
use super::*;
use crate::{SimRuntime, movement::placement, world::spawn_unit};
use c6_core::PlotId;
use c6_rules::{
    Terrain,
    barbarians::{ClanKind, TribeKind, TribeName},
};
use c6_state::{Board, Player};

fn publish(sim: &mut Simulator) {
    sim.runtime.sync_spatial(&sim.state, &mut sim.deltas);
    sim.publish_sight();
    sim.runtime.sync_spatial(&sim.state, &mut sim.deltas);
    sim.runtime.verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn a_departed_courier_throttles_the_next_clan_without_leaving_a_delivery_job() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(20, 12, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    let mut runtime = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut runtime);
    // A claim following the sight cannot change who was throttled or
    // redirect a messenger to a city the scout did not see.
    let mut transferred = s.clone();
    let mut w = transferred.world_mut(&mut log);
    let other_city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        trader,
        UnitId::NONE,
        PlotId::new(175),
        String::new(),
    );
    visibility::refresh_all(r, &mut w, &mut runtime);
    let mut sim = Simulator::from_snapshot(transferred).with_runtime_verification(true);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.move_unit(scout, at);
    w.transfer_territory(other_city, farm);
    publish(&mut sim);
    assert_eq!(sim.state().raid_allowed_turn(payer), sim.state().turn() + 9);
    assert_eq!(sim.state().raid_allowed_turn(trader), 0);
    assert!(sim.state().tribes()[one.index()].report.is_none());

    for split in [false, true] {
        let mut sim = Simulator::from_snapshot(s.clone()).with_runtime_verification(true);
        placement::relocate(r, &mut sim.state.world_mut(&mut sim.deltas), scout, at);
        if split {
            publish(&mut sim);
            assert_eq!(sim.state().tribes()[one.index()].report.unwrap().city, city);
        }
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.transfer_unit(builder, trader);
        w.remove_unit(scout);
        publish(&mut sim);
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
        let mut w = sim.state.world_mut(&mut sim.deltas);
        let replacement = spawn_unit(r, &mut w, barb, i.scout, PlotId::new(108), Some(two));
        w.edit_tribe(two, |t| t.scout = replacement);
        w.move_unit(replacement, PlotId::new(107));
        publish(&mut sim);
        assert!(sim.state().tribes()[two.index()].report.is_none());
        assert_eq!(sim.state().raid_allowed_turn(payer), allowed);
        let mut w = sim.state.world_mut(&mut sim.deltas);
        w.set_turn(allowed);
        w.move_unit(replacement, at);
        w.move_unit(replacement, PlotId::new(107));
        publish(&mut sim);
        let report = sim.state().tribes()[two.index()].report.unwrap();
        assert_eq!((report.city, report.owner), (city, payer));
    }
}
