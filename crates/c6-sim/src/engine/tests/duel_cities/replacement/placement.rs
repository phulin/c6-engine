//! Placement order survives a save, the disappearance of an entire layer
//! and replacement of a unit with a newly initialized one.
use super::*;
use crate::movement::{borders, placement};
use c6_core::{ImprovementKind, UnitKind};
use c6_rules::UnitDef;

#[test]
fn first_placement_orders_later_expulsions_even_after_the_layer_empties() {
    let r = stock_rules();
    for (first, second) in [
        (UnitKind::Trader, UnitKind::Missionary),
        (UnitKind::Missionary, UnitKind::Trader),
    ] {
        let (mut s, _, ring) = grants::settlement();
        let p = ring[1];
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let old = spawn_unit(&mut w, CHINA, first, p, None);
        let mut sim = ready(s);
        replay(&mut sim, Command::Unit(UnitOrder::Delete { unit: old }));
        let mut s: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let mut w = s.world_mut(&mut context);
        let late = spawn_unit(&mut w, CHINA, second, p, None);
        let early = spawn_unit(&mut w, CHINA, first, p, None);
        let guard = spawn_unit(&mut w, CHINA, UnitKind::Warrior, p, None);
        w.set_terrain(p, Terrain::Mountain, false);
        assert_eq!(
            s.unit_layers().collect::<Vec<_>>(),
            [
                UnitDef::PRIMARY,
                r.unit(first).layer_mask(),
                r.unit(second).layer_mask()
            ]
        );
        let mut rt = SimRuntime::rebuild(&s);
        borders::center(&mut s.world_with_rules(r, &mut rt), p);
        assert!(
            [guard, early, late]
                .map(|u| s.arrival_order(u))
                .windows(2)
                .all(|ids| ids[0] < ids[1])
        );

        rt.verify_matches_rebuild(&s).unwrap();
    }
}

#[test]
fn paradrop_uses_first_primary_arrival_but_validates_all_foreign_occupants() {
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let center = s.cities().get(city).unwrap().plot;
    let kind = r.units.iter().find(|d| d.flags.paradrop).unwrap().kind;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let to = ring[0];
    let unit = spawn_unit(&mut w, CHINA, kind, center, None);
    spawn_unit(&mut w, CHINA, UnitKind::Trader, to, None);
    let archer = spawn_unit(&mut w, CHINA, UnitKind::Archer, to, None);
    let worker = spawn_unit(&mut w, CHINA, UnitKind::Builder, to, None);
    let cmd = Command::Movement(MovementOrder::Paradrop { unit, to });
    assert!(ready(s.clone()).validate(CHINA, &cmd).is_err());
    let mut w = s.world_mut(&mut context);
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
    spawn_unit(
        &mut s.world_with_rules(r, &mut context),
        ROME,
        UnitKind::Builder,
        to,
        None,
    );
    let mut sim = ready(s);
    let before = sim.snapshot();
    assert!(sim.execute(CHINA, cmd).is_err());
    assert_eq!(sim.state(), &before);
}

#[test]
fn replacing_a_slinger_preserves_the_fort_grant_and_reorders_the_stack() {
    let (mut s, _, ring) = grants::settlement();
    let p = ring[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(CHINA).unwrap().set_gold(100000);
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Archery.index());
    w.set_improvement(p, ImprovementKind::Fort);
    let unit = spawn_unit(&mut w, CHINA, UnitKind::Slinger, p, None);
    let worker = spawn_unit(&mut w, CHINA, UnitKind::Builder, p, None);
    w.link_escort(unit, worker);
    let mut sim = ready(s);
    replay(&mut sim, Command::Unit(UnitOrder::UpgradeUnit { unit }));
    assert!(sim.state().units().get(unit).is_none());
    let ids = sim.runtime().units_at(p).collect::<Vec<_>>();
    assert_eq!(ids[0], worker);
    let replacement = sim.state().units().get(ids[1]).unwrap();
    assert_eq!(replacement.kind, UnitKind::Archer);
    assert_eq!(replacement.fortified_turns, 2);
    assert!(replacement.escort.is_none());
}

// Online 620841 upgrades a Warrior with Commando to Line Infantry.
// The successor has no moves left at 620867, then gets three at 625907.
#[test]
fn commando_still_adds_a_move_after_upgrading_across_multiple_eras() {
    let r = stock_rules();
    let (mut s, city, _) = grants::settlement();
    let p = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut kind = UnitKind::Warrior;
    {
        let player = w.player_mut(CHINA).unwrap();
        player.set_gold(1000000);
        while r.unit(kind).key != "line_infantry" {
            kind = r.unit(kind).upgrade_to.unwrap();
            player
                .techs
                .insert(r.unit(kind).prereq_tech.unwrap().index());
        }
        player.strategic_stock[r.unit(kind).prereq_resource.unwrap().index()] = 40;
    }
    let unit = spawn_unit(&mut w, CHINA, UnitKind::Warrior, p, None);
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
    let (mut s, _, ring) = grants::settlement();
    let p = ring[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_improvement(p, ImprovementKind::Fort);
    let guard = spawn_unit(&mut w, CHINA, UnitKind::Warrior, p, None);
    let worker = spawn_unit(&mut w, CHINA, UnitKind::Builder, p, None);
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
    let r = stock_rules();
    let (mut s, _, ring) = grants::settlement();
    let p = ring[0];
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let guard = spawn_unit(&mut w, CHINA, UnitKind::Warrior, p, None);
    let worker = spawn_unit(&mut w, CHINA, UnitKind::Builder, p, None);
    w.link_escort(guard, worker);
    w.move_one(worker, ring[1]);
    let ram = spawn_unit(&mut w, CHINA, UnitKind::BatteringRam, p, None);
    let mut s = ready(s).snapshot();
    let mut rt = SimRuntime::rebuild(&s);
    placement::place_valid_prefix(&mut s.world_with_rules(r, &mut rt), worker, p);

    rt.verify_matches_rebuild(&s).unwrap();
    assert_eq!(rt.units_at(p).collect::<Vec<_>>(), [ram, guard, worker]);
    assert_eq!(s.formation_plot(s.units().get(worker).unwrap()), p);
}

#[test]
fn founding_grant_ranks_for_the_first_arrival_without_its_escort() {
    let (mut s, city, ring) = grants::settlement();
    let p = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let late = spawn_unit(&mut w, CHINA, UnitKind::Warrior, ring[1], None);
    let first = spawn_unit(&mut w, CHINA, UnitKind::Slinger, p, None);
    let worker = spawn_unit(&mut w, CHINA, UnitKind::Builder, p, None);
    w.link_escort(first, worker);
    w.move_unit(late, p);
    for &q in &ring {
        spawn_unit(&mut w, CHINA, UnitKind::Builder, q, None);
    }
    let mut s = ready(s).snapshot();
    let mut w = s.world_mut(&mut context);
    economy::construction::grant_founding(&mut w, city, UnitKind::Warrior);
    let new = *s.players().get(CHINA).unwrap().units.last().unwrap();
    let to = s.units().get(new).unwrap().plot;
    assert!(ring.contains(&to));
    assert_eq!(s.units().get(worker).unwrap().plot, p);
    assert_eq!(s.units().get(first).unwrap().plot, p);
}

#[test]
fn airstrip_loss_selects_a_plot_by_roster_then_the_first_carrier_to_arrive() {
    use crate::state::air::Base;
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for id in [city, capital(w.state(), CHINA)] {
        let p = w.state().cities().get(id).unwrap().plot;
        let unit = spawn_unit(&mut w, CHINA, UnitKind::Bomber, p, None);
        w.base_aircraft(unit, Base::Center(id));
    }
    let field = ring[0];
    let port = ring[1];
    w.set_improvement_by(field, ImprovementKind::Airstrip, Some(CHINA));
    let unit = spawn_unit(&mut w, CHINA, UnitKind::Fighter, field, None);
    w.base_aircraft(unit, Base::Airstrip(field));
    w.set_improvement_pillaged(field, true);
    for p in &ring[1..4] {
        w.set_terrain(*p, Terrain::Coast, false);
    }
    let older = spawn_unit(&mut w, CHINA, UnitKind::AircraftCarrier, ring[2], None);
    spawn_unit(&mut w, CHINA, UnitKind::AircraftCarrier, ring[3], None);
    let earlier = spawn_unit(&mut w, CHINA, UnitKind::AircraftCarrier, port, None);
    w.move_unit(older, port);
    let mut s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut rt = SimRuntime::rebuild(&s);
    combat::air::opening(&mut s.world_with_rules(r, &mut rt), CHINA);
    assert_eq!(s.flight(unit).unwrap().base, Base::Carrier(earlier));

    rt.verify_matches_rebuild(&s).unwrap();
    assert_eq!(
        rt.units_at(port).collect::<Vec<_>>(),
        [earlier, older, unit]
    );
}

#[test]
fn alternate_rejects_a_hostile_center_for_civilians_but_honors_trader_passage() {
    use c6_core::BitSet;
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let center = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_war(ROME, CHINA, true);
    let worker = spawn_unit(&mut w, ROME, UnitKind::Builder, ring[0], None);
    let trader = spawn_unit(&mut w, ROME, UnitKind::Trader, ring[0], None);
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
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let center = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(CHINA)
        .unwrap()
        .civics
        .insert(r.border_civic.unwrap().index());
    let foreign = spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
    spawn_unit(&mut w, CHINA, UnitKind::Warrior, center, None);
    for foreign_first in [true, false] {
        let mut branch = s.clone();
        let mut w = branch.world_mut(&mut context);
        if !foreign_first {
            w.move_unit(foreign, ring[0]);
            w.move_unit(foreign, center);
        }
        let mut branch: GameState =
            serde_json::from_slice(&serde_json::to_vec(&ready(branch).snapshot()).unwrap())
                .unwrap();
        economy::construction::grant_founding(
            &mut branch.world_with_rules(r, &mut crate::SimRuntime::setup()),
            city,
            UnitKind::Warrior,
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
