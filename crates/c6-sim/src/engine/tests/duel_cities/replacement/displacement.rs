//! Displacement during the two placements of the same Duel settlement.
use super::{
    grants::{assault, settlement},
    *,
};
use crate::{
    diplomacy::{conquest, deals::Order, loyalty::Rebellion},
    lifecycle::ownership,
};
use c6_state::{
    StandingOrder,
    air::Base,
    diplomacy::{CitySettlement, WarCause},
};

#[test]
fn liberation_checks_the_center_before_the_forts_return_then_honors_open_borders() {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let center = w.state().cities().get(city).unwrap().plot;
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    let from = ring
        .iter()
        .copied()
        .find(|&p| !w.state().units().iter().any(|(_, u)| u.plot == p))
        .unwrap();
    visibility::survey_world(r, &mut w, ROME);
    let mut s = assault(s, city, from, ROME).snapshot();
    assert_eq!(s.pending_capture().unwrap().previous_owner, free);
    let guard = s
        .units()
        .iter()
        .find(|(_, u)| u.plot == center && u.owner == ROME)
        .unwrap()
        .0;
    let mut w = s.world_mut(&mut log);
    for &p in &ring {
        w.set_improvement(p, i.fort);
    }
    let charge = spawn_unit(r, &mut w, ROME, i.builder, center, None);
    w.link_escort(guard, charge);
    w.edit_unit(guard, |u| u.standing_order = StandingOrder::Skip);
    for open in [true, false] {
        let mut state = s.clone();
        state
            .world_mut(&mut log)
            .set_open_borders(CHINA, ROME, open);
        let mut sim = ready(state);
        replay(&mut sim, decide(city, CaptureDisposition::Liberate));
        let s = sim.state();
        let g = s.units().get(guard).unwrap();
        assert_eq!(g.standing_order, StandingOrder::None);
        assert_eq!(s.units().get(charge).unwrap().plot, g.plot);
        assert_eq!(s.escort_group(guard).members().count(), 2);
        assert_eq!(ring.contains(&g.plot), open);
        assert_eq!(g.fortified_turns, 0);
        for &p in &ring {
            assert_eq!(s.board().improvement_owner(p), Some(CHINA));
            assert_eq!(s.board().improvement(p), Some(i.fort));
        }
    }
}

#[test]
fn free_guards_skip_wonder_districts_and_a_linked_garrison_leaves_the_restored_encampment() {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.complete_wonder(i.pyramids, city, ring[0]);
    w.complete_wonder(i.oracle, city, ring[1]);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: i.encampment,
            plot: ring[2],
        },
    );
    let guard = spawn_unit(r, &mut w, CHINA, i.warrior, ring[2], None);
    let charge = spawn_unit(r, &mut w, CHINA, i.builder, ring[2], None);
    w.link_escort(guard, charge);
    w.edit_unit(guard, |u| u.standing_order = StandingOrder::Skip);
    visibility::survey_world(r, &mut w, CHINA);
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    let c = w.state().cities().get(city).unwrap();
    let roster = &c.identity.independent.as_ref().unwrap().roster;
    assert_eq!(roster.len(), 2);
    for (&id, &p) in roster.iter().zip(&ring[3..]) {
        let unit = w.state().units().get(id).unwrap();
        assert_eq!((unit.owner, unit.plot), (free, p));
    }
    let g = w.state().units().get(guard).unwrap();
    assert_ne!(g.plot, ring[2]);
    assert_eq!(g.standing_order, StandingOrder::None);
    assert_eq!(w.state().units().get(charge).unwrap().plot, g.plot);
    let mut sim = ready(s);
    replay(&mut sim, Command::ForceEndTurn);
}

#[test]
fn peace_return_rechecks_the_whole_purchase_including_an_embarked_escort_and_patrol() {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.begin_war(ROME, CHINA, WarCause::Formal);
    visibility::survey_world(r, &mut w, ROME);
    let mut sim = assault(s, city, ring[3], ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    w.set_turn(15);
    w.player_mut(ROME)
        .unwrap()
        .insert_tech(r.embark_tech.unwrap());
    w.set_terrain(ring[0], Terrain::Coast, false);
    let guard = spawn_unit(r, &mut w, ROME, i.warrior, ring[0], None);
    let charge = spawn_unit(r, &mut w, ROME, i.builder, ring[0], None);
    for id in [guard, charge] {
        w.edit_unit(id, |u| u.embarked = true);
    }
    w.link_escort(guard, charge);
    w.set_improvement(ring[1], i.airstrip);
    let fighter = spawn_unit(r, &mut w, ROME, i.fighter, ring[1], None);
    w.base_aircraft(fighter, Base::Airstrip(ring[1]));
    w.patrol(fighter, Some(ring[2]));
    let mut sim = ready(s);
    let mut terms = conquest::peace_terms(sim.state(), ROME, CHINA).unwrap();
    terms.peace.as_mut().unwrap()[0].settlement = CitySettlement::Return;
    replay(&mut sim, Command::Deal(Order::Offer { to: CHINA, terms }));
    let mut s = sim.snapshot();
    s.world_mut(&mut log).set_active_player(CHINA);
    let mut sim = ready(s);
    replay(&mut sim, Command::Deal(Order::Accept { from: ROME }));
    let s = sim.state();
    assert_eq!(s.cities().get(city).unwrap().owner, CHINA);
    assert_eq!(s.board().improvement_owner(ring[1]), Some(CHINA));
    assert!(!sim.runtime().units_at(ring[2]).any(|id| id == fighter));
    let g = s.units().get(guard).unwrap();
    assert_ne!(s.board().city_owner(g.plot), Some(city));
    assert_eq!(s.units().get(charge).unwrap().plot, g.plot);
    for id in [guard, charge] {
        assert_eq!(
            s.units().get(id).unwrap().embarked,
            s.board().terrain(g.plot).is_water()
        );
    }
}

#[test]
fn revolt_displaces_combatants_before_restoring_forts_but_leaves_legal_civilians_and_existing_stacks()
 {
    let (r, i) = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let center = w.state().cities().get(city).unwrap().plot;
    let camp = ring[0];
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: i.encampment,
            plot: camp,
        },
    );
    // Every adjacent exit hosts a fort, including the outer purchases.
    // The center is defensible and excluded from alternate searches.
    let b = w.state().board();
    let exits: Vec<_> = b
        .geometry()
        .neighborhood(camp, 1)
        .skip(1)
        .filter(|&p| {
            p != center
                && b.is_passable_land(p)
                && b.owner(p).is_none_or(|owner| owner == CHINA)
                && !b.has_structure(p)
                && !b.has_camp(p)
                && !b.has_goody(p)
        })
        .collect();
    for &p in &exits {
        w.transfer_territory(city, p);
        w.set_improvement(p, i.fort);
    }
    let guard = spawn_unit(r, &mut w, CHINA, i.warrior, camp, None);
    let civilian = spawn_unit(r, &mut w, CHINA, i.builder, center, None);
    let stack = [i.warrior, i.scout].map(|kind| spawn_unit(r, &mut w, CHINA, kind, ring[3], None));
    visibility::survey_world(r, &mut w, CHINA);
    let free = ownership::rebel(r, &mut w, city, Rebellion::Free).unwrap();
    let s = w.state();
    assert_eq!(s.units().get(civilian).unwrap().plot, center);
    for id in stack {
        assert_eq!(s.units().get(id).unwrap().plot, ring[3]);
    }
    let g = s.units().get(guard).unwrap();
    assert_ne!(g.plot, ring[3]);
    assert!(exits.contains(&g.plot));
    assert_eq!(s.board().improvement_owner(g.plot), Some(free));
    assert_eq!(s.board().improvement(g.plot), Some(i.fort));
    assert!(r.improvement(i.fort).grant_fortification > 0);
    assert_eq!(g.fortified_turns, 0);
}
