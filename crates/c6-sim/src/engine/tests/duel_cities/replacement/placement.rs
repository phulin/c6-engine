//! Placement order survives a save, the disappearance of an entire layer
//! and replacement of a unit with a newly initialized one.
use super::*;
use crate::movement::{borders, placement};
use c6_rules::UnitDef;
use c6_state::Delta;

#[test]
fn first_placement_orders_later_expulsions_even_after_the_layer_empties() {
    let (r, i) = stock_rules();
    for (first, second) in [(i.trader, i.missionary), (i.missionary, i.trader)] {
        let (mut s, _, ring) = grants::settlement();
        let p = ring[1];
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let old = spawn_unit(r, &mut w, CHINA, first, p, None);
        let mut sim = ready(s);
        replay(&mut sim, Command::Unit(UnitOrder::Delete { unit: old }));
        let mut s: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let mut w = s.world_mut(&mut log);
        let late = spawn_unit(r, &mut w, CHINA, second, p, None);
        let early = spawn_unit(r, &mut w, CHINA, first, p, None);
        let guard = spawn_unit(r, &mut w, CHINA, i.warrior, p, None);
        w.set_terrain(p, Terrain::Mountain, false);
        assert_eq!(
            s.unit_layers().collect::<Vec<_>>(),
            [
                UnitDef::PRIMARY,
                r.unit(first).layer_mask(),
                r.unit(second).layer_mask()
            ]
        );
        let mut log = DeltaLog::new();
        let mut rt = SimRuntime::rebuild(&s);
        borders::center(r, &mut s.world_mut(&mut log), p);
        let displaced = log
            .entries()
            .iter()
            .filter_map(|d| match d {
                Delta::UnitMoved { id, from, .. } if *from == p => Some(*id),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(displaced, [guard, early, late]);
        rt.sync_spatial(r, &s, &mut log);
        rt.verify_matches_rebuild(&s).unwrap();
    }
}

#[test]
fn paradrop_uses_first_primary_arrival_but_validates_all_foreign_occupants() {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let center = s.cities().get(city).unwrap().plot;
    let kind = r.units.iter().find(|d| d.flags.paradrop).unwrap().kind;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let to = ring[0];
    let unit = spawn_unit(r, &mut w, CHINA, kind, center, None);
    spawn_unit(r, &mut w, CHINA, i.trader, to, None);
    let archer = spawn_unit(r, &mut w, CHINA, i.archer, to, None);
    let worker = spawn_unit(r, &mut w, CHINA, i.builder, to, None);
    let cmd = Command::Movement(MovementOrder::Paradrop { unit, to });
    assert!(ready(s.clone()).validate(CHINA, &cmd).is_err());
    let mut w = s.world_mut(&mut log);
    w.move_unit(archer, ring[1]);
    w.move_unit(archer, to);
    let mut sim = ready(s.clone());
    replay(&mut sim, cmd.clone());
    let primary = sim
        .runtime()
        .units_at(to)
        .filter(|&id| {
            r.unit(sim.state().units().get(id).unwrap().kind)
                .on_primary_layer()
        })
        .collect::<Vec<_>>();
    assert_eq!(primary, [worker, archer, unit]);
    spawn_unit(r, &mut s.world_mut(&mut log), ROME, i.builder, to, None);
    let mut sim = ready(s);
    let before = sim.snapshot();
    assert!(sim.execute(CHINA, cmd).is_err());
    assert_eq!(sim.state(), &before);
}

#[test]
fn replacing_a_slinger_preserves_the_fort_grant_and_reorders_the_stack() {
    let (r, i) = stock_rules();
    let (mut s, _, ring) = grants::settlement();
    let p = ring[0];
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(CHINA).unwrap().set_gold(100000);
    w.player_mut(CHINA).unwrap().insert_tech(i.archery);
    w.set_improvement(p, i.fort);
    let unit = spawn_unit(r, &mut w, CHINA, i.slinger, p, None);
    let worker = spawn_unit(r, &mut w, CHINA, i.builder, p, None);
    w.link_escort(unit, worker);
    let mut sim = ready(s);
    replay(&mut sim, Command::Unit(UnitOrder::UpgradeUnit { unit }));
    assert!(sim.state().units().get(unit).is_none());
    let ids = sim.runtime().units_at(p).collect::<Vec<_>>();
    assert_eq!(ids[0], worker);
    let replacement = sim.state().units().get(ids[1]).unwrap();
    assert_eq!(replacement.kind, i.archer);
    assert_eq!(replacement.fortified_turns, 2);
    assert!(replacement.escort.is_none());
}

// Online 620841 upgrades a Warrior with Commando to Line Infantry.
// The successor has no moves left at 620867, then gets three at 625907.
#[test]
fn commando_still_adds_a_move_after_upgrading_across_multiple_eras() {
    let (r, i) = stock_rules();
    let (mut s, city, _) = grants::settlement();
    let p = s.cities().get(city).unwrap().plot;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut kind = i.warrior;
    {
        let mut player = w.player_mut(CHINA).unwrap();
        player.set_gold(1000000);
        while r.unit(kind).key != "line_infantry" {
            kind = r.unit(kind).upgrade_to.unwrap();
            player.insert_tech(r.unit(kind).prereq_tech.unwrap());
        }
        player.strategic_stock_mut()[r.unit(kind).prereq_resource.unwrap().index()] = 40;
    }
    let unit = spawn_unit(r, &mut w, CHINA, i.warrior, p, None);
    w.edit_unit(unit, |u| {
        for key in ["battlecry", "commando"] {
            let promotion = r.promotions.iter().find(|d| d.key == key).unwrap();
            u.promotions.insert(promotion.kind.index());
        }
        u.movement = c6_core::MovementPoints::from_whole(3);
    });
    let mut sim = ready(s);
    replay(&mut sim, Command::Unit(UnitOrder::UpgradeUnit { unit }));
    let successor = sim
        .runtime()
        .units_at(p)
        .find(|&id| sim.state().units().get(id).unwrap().kind == kind)
        .unwrap();
    assert_ne!(successor, unit);
    assert!(
        sim.state()
            .units()
            .get(successor)
            .unwrap()
            .movement
            .is_zero()
    );
    assert_eq!(
        crate::movement::max_movement(r, sim.state(), successor).q8(),
        768
    );
}

#[test]
fn exit_formation_reinserts_only_the_departing_unit_and_keeps_fort_defense() {
    let (r, i) = stock_rules();
    let (mut s, _, ring) = grants::settlement();
    let p = ring[0];
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_improvement(p, i.fort);
    let guard = spawn_unit(r, &mut w, CHINA, i.warrior, p, None);
    let worker = spawn_unit(r, &mut w, CHINA, i.builder, p, None);
    w.link_escort(guard, worker);
    let mut sim = ready(s);
    let previous = sim.state().arrival_order(worker);
    replay(
        &mut sim,
        Command::Movement(MovementOrder::BreakEscort { unit: guard }),
    );
    assert_eq!(sim.state().arrival_order(worker), previous);
    assert_eq!(
        sim.runtime().units_at(p).collect::<Vec<_>>(),
        [worker, guard]
    );
    assert_eq!(sim.state().units().get(guard).unwrap().fortified_turns, 2);
}

#[test]
fn reuniting_a_displaced_formation_reinserts_every_member_in_formation_order() {
    let (r, i) = stock_rules();
    let (mut s, _, ring) = grants::settlement();
    let p = ring[0];
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let guard = spawn_unit(r, &mut w, CHINA, i.warrior, p, None);
    let worker = spawn_unit(r, &mut w, CHINA, i.builder, p, None);
    w.link_escort(guard, worker);
    w.move_one(worker, ring[1]);
    let ram = spawn_unit(r, &mut w, CHINA, i.battering_ram, p, None);
    let mut s = ready(s).snapshot();
    let mut rt = SimRuntime::rebuild(&s);
    let mut log = DeltaLog::new();
    placement::place_valid_prefix(r, &mut s.world_mut(&mut log), worker, p);
    rt.sync_spatial(r, &s, &mut log);
    rt.verify_matches_rebuild(&s).unwrap();
    assert_eq!(rt.units_at(p).collect::<Vec<_>>(), [ram, guard, worker]);
    assert_eq!(s.formation_plot(s.units().get(worker).unwrap()), p);
}

#[test]
fn founding_grant_ranks_for_the_first_arrival_without_its_escort() {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let p = s.cities().get(city).unwrap().plot;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let late = spawn_unit(r, &mut w, CHINA, i.warrior, ring[1], None);
    let first = spawn_unit(r, &mut w, CHINA, i.slinger, p, None);
    let worker = spawn_unit(r, &mut w, CHINA, i.builder, p, None);
    w.link_escort(first, worker);
    w.move_unit(late, p);
    for &q in &ring {
        spawn_unit(r, &mut w, CHINA, i.builder, q, None);
    }
    let mut s = ready(s).snapshot();
    let mut w = s.world_mut(&mut log);
    economy::construction::grant_founding(r, &mut w, city, i.warrior);
    let new = *s.players().get(CHINA).unwrap().units.last().unwrap();
    let to = s.units().get(new).unwrap().plot;
    assert!(ring.contains(&to));
    assert_eq!(s.units().get(worker).unwrap().plot, p);
    assert_eq!(s.units().get(first).unwrap().plot, p);
}

#[test]
fn airstrip_loss_selects_a_plot_by_roster_then_the_first_carrier_to_arrive() {
    use c6_state::air::Base;
    let (r, i) = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for id in [city, capital(w.state(), CHINA)] {
        let p = w.state().cities().get(id).unwrap().plot;
        let unit = spawn_unit(r, &mut w, CHINA, i.bomber, p, None);
        w.base_aircraft(unit, Base::Center(id));
    }
    let field = ring[0];
    let port = ring[1];
    w.set_improvement_by(field, i.airstrip, Some(CHINA));
    let unit = spawn_unit(r, &mut w, CHINA, i.fighter, field, None);
    w.base_aircraft(unit, Base::Airstrip(field));
    w.set_improvement_pillaged(field, true);
    for p in &ring[1..4] {
        w.set_terrain(*p, Terrain::Coast, false);
    }
    let older = spawn_unit(r, &mut w, CHINA, i.aircraft_carrier, ring[2], None);
    spawn_unit(r, &mut w, CHINA, i.aircraft_carrier, ring[3], None);
    let earlier = spawn_unit(r, &mut w, CHINA, i.aircraft_carrier, port, None);
    w.move_unit(older, port);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut log = DeltaLog::new();
    let mut rt = SimRuntime::rebuild(&s);
    combat::air::opening(r, &mut s.world_mut(&mut log), CHINA);
    assert_eq!(s.flight(unit).unwrap().base, Base::Carrier(earlier));
    rt.sync_spatial(r, &s, &mut log);
    rt.verify_matches_rebuild(&s).unwrap();
    assert_eq!(
        rt.units_at(port).collect::<Vec<_>>(),
        [earlier, older, unit]
    );
}

#[test]
fn alternate_rejects_a_hostile_center_for_civilians_but_honors_trader_passage() {
    use c6_core::BitSet;
    let (r, i) = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let center = s.cities().get(city).unwrap().plot;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_war(ROME, CHINA, true);
    let worker = spawn_unit(r, &mut w, ROME, i.builder, ring[0], None);
    let trader = spawn_unit(r, &mut w, ROME, i.trader, ring[0], None);
    let mut seen = BitSet::new(s.board().plot_count());
    seen.insert(center.index());
    for (id, expected) in [(worker, None), (trader, Some(center))] {
        let u = s.units().get(id).unwrap();
        assert!(placement::valid_at(r, &s, u, center));
        assert_eq!(
            placement::alternate_for_member(r, &s, u, u.plot, &seen, |_| false),
            expected
        );
    }
}

#[test]
fn founding_origin_uses_the_first_arrivals_border_rights_after_reload() {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let center = s.cities().get(city).unwrap().plot;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(CHINA)
        .unwrap()
        .insert_civic(r.border_civic.unwrap());
    let foreign = spawn_unit(r, &mut w, ROME, i.warrior, center, None);
    spawn_unit(r, &mut w, CHINA, i.warrior, center, None);
    for foreign_first in [true, false] {
        let mut branch = s.clone();
        let mut w = branch.world_mut(&mut log);
        if !foreign_first {
            w.move_unit(foreign, ring[0]);
            w.move_unit(foreign, center);
        }
        let mut branch: GameState =
            serde_json::from_slice(&serde_json::to_vec(&ready(branch).snapshot()).unwrap())
                .unwrap();
        economy::construction::grant_founding(
            r,
            &mut branch.world_mut(&mut DeltaLog::new()),
            city,
            i.warrior,
        );
        let new = *branch.players().get(CHINA).unwrap().units.last().unwrap();
        let p = branch.units().get(new).unwrap().plot;
        if foreign_first {
            assert_eq!(p, center);
        } else {
            assert!(ring.contains(&p));
        }
    }
}
