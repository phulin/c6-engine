//! Replayed activations on the seed-one Duel. Stage later infrastructure
//! before giving the opposing side control of the surrounding units.
use super::grants::{assault, settlement};
use super::*;
use crate::state::{air::Base, climate::Lowland};
use crate::{BuilderAction, climate, disasters};
use c6_core::UnitKind;
use c6_core::{ImprovementKind, ResourceKind};
use c6_rules::Feature;

fn sites<const N: usize>(s: &GameState) -> [PlotId; N] {
    let b = s.board();
    let g = b.geometry();
    let mut result = Vec::new();
    for i in 0..b.plot_count() {
        let p = PlotId::new(i as u32);
        if b.is_passable_land(p)
            && b.owner(p).is_none()
            && !b.has_camp(p)
            && !b.has_goody(p)
            && b.natural_wonder(p).is_none()
            && s.units().iter().all(|(_, u)| g.distance(u.plot, p) > 4)
            && s.cities().iter().all(|(_, c)| g.distance(c.plot, p) > 4)
            && result.iter().all(|&q| g.distance(p, q) > 2)
        {
            result.push(p);
            if result.len() == N {
                break;
            }
        }
    }
    result.try_into().unwrap()
}

fn install(w: &mut WorldMut<'_>, p: PlotId, k: ImprovementKind, owner: PlayerId) {
    w.set_terrain(
        p,
        if stock_rules().improvement(k).tunnel {
            Terrain::Mountain
        } else {
            Terrain::Plains
        },
        false,
    );
    w.set_feature(p, Feature::None);
    w.set_resource(p, ResourceKind::NONE);
    w.set_improvement_by(p, k, Some(owner));
}

fn war(w: &mut WorldMut<'_>) {
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
}

#[test]
fn occupation_walks_live_slots_and_rechecks_the_former_tail() {
    let mut s = duel();
    let [a, b, c, d] = sites(&s);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    war(&mut w);
    for (p, k) in [
        (d, ImprovementKind::Fort),
        (a, ImprovementKind::Airstrip),
        (c, ImprovementKind::Airstrip),
        (b, ImprovementKind::Fort),
    ] {
        install(&mut w, p, k, CHINA);
        spawn_unit(&mut w, ROME, UnitKind::Warrior, p, None);
        w.damage_improvement(p);
    }
    let mut sim = ready(s);
    assert_eq!(sim.state().board().improvement_order(CHINA), [d, a, c, b]);
    assert_eq!(combat::terrain_defense_bonus(sim.state(), d), 0);
    replay(&mut sim, Command::ForceEndTurn);
    let s = sim.state();
    assert_eq!(s.active_player(), CHINA);
    // Removing d skips a. Removing c leaves b in the old tail.
    assert_eq!(s.board().improvement_order(ROME), [d, c, b]);
    assert_eq!(s.board().improvement_order(CHINA), [a]);
    for p in [a, b, c, d] {
        assert_eq!(s.board().owner(p), None);
        assert_eq!(s.board().is_improvement_pillaged(p), p == a);
        assert_eq!(
            s.players().get(CHINA).unwrap().visible.contains(p.index()),
            p == a
        );
    }
    assert_eq!(combat::terrain_defense_bonus(s, d), 4);
    for _ in 0..6 {
        replay(&mut sim, Command::ForceEndTurn);
        if sim.state().active_player() == CHINA {
            break;
        }
    }
    assert_eq!(sim.state().board().improvement_order(ROME), [d, c, b, a]);
    assert!(!sim.state().board().is_improvement_pillaged(a));
}

#[test]
fn an_intervening_city_improvement_counts_but_a_foreign_one_does_not() {
    let mut s = duel();
    let [a, b, c, other] = sites(&s);
    let city = s.cities().get(capital(&s, CHINA)).unwrap();
    let home = *city
        .territory
        .iter()
        .find(|&&p| p != city.plot && s.board().is_passable_land(p))
        .unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    war(&mut w);
    for (p, owner) in [
        (a, CHINA),
        (home, CHINA),
        (b, CHINA),
        (other, ROME),
        (c, CHINA),
    ] {
        install(&mut w, p, ImprovementKind::Fort, owner);
    }
    let tunnel = sites::<5>(w.state())[4];
    install(&mut w, tunnel, ImprovementKind::MountainTunnel, CHINA);
    for p in [a, b, c] {
        spawn_unit(&mut w, ROME, UnitKind::Warrior, p, None);
    }
    let mut sim = ready(s);
    replay(&mut sim, Command::ForceEndTurn);
    assert_eq!(sim.state().board().improvement_order(ROME), [other, a, b]);
    assert_eq!(
        sim.state().board().improvement_order(CHINA),
        [home, c, tunnel]
    );
    assert_eq!(
        sim.state().board().outside_improvements(),
        [other, c, tunnel, a, b]
    );
}

#[test]
fn an_overrun_aircraft_can_reach_a_second_overrun_strip_before_capture() {
    let mut s = duel();
    let [first] = sites(&s);
    let b = s.board();
    let second = b
        .geometry()
        .neighborhood(first, 3)
        .find(|&p| {
            p != first
                && b.is_passable_land(p)
                && !b.has_camp(p)
                && !b.has_goody(p)
                && b.natural_wonder(p).is_none()
        })
        .unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    war(&mut w);
    for p in [first, second] {
        install(&mut w, p, ImprovementKind::Airstrip, CHINA);
        spawn_unit(&mut w, ROME, UnitKind::Warrior, p, None);
    }
    let plane = spawn_unit(&mut w, CHINA, UnitKind::Fighter, first, None);
    w.base_aircraft(plane, Base::Airstrip(first));
    let mut sim = ready(s);
    replay(&mut sim, Command::ForceEndTurn);
    assert_eq!(sim.state().board().improvement_order(ROME), [first, second]);
    assert!(sim.state().flight(plane).is_none());
    assert!(sim.state().units().get(plane).is_none());
}

#[test]
fn border_purchase_reconstructs_only_foreign_sites_and_reorders_portals() {
    let mut s = duel();
    let city = capital(&s, ROME);
    let g = s.board().geometry();
    let home = s.cities().get(city).unwrap().plot;
    let mut ring = g.neighborhood(home, 2).filter(|&p| {
        g.distance(home, p) == 2
            && s.board().owner(p).is_none()
            && !s.board().has_goody(p)
            && !s.board().has_camp(p)
            && s.board().natural_wonder(p).is_none()
            && s.units().iter().all(|(_, u)| u.plot != p)
    });
    let [a, b, t] = std::array::from_fn(|_| ring.next().unwrap());
    drop(ring);
    let [remote] = sites(&s);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_gold(ROME, 100_000);
    install(&mut w, t, ImprovementKind::MountainTunnel, CHINA);
    install(&mut w, a, ImprovementKind::Fort, ROME);
    install(&mut w, b, ImprovementKind::Airstrip, CHINA);
    install(&mut w, remote, ImprovementKind::Fort, ROME);
    for p in [a, b] {
        w.damage_improvement(p);
    }
    let mut sim = ready(s);
    for plot in [a, b, t] {
        replay(
            &mut sim,
            Command::City(CityOrder::PurchasePlot { city, plot }),
        );
    }
    let s = sim.state();
    assert_eq!(s.board().improvement_order(ROME), [a, remote, b, t]);
    assert_eq!(s.board().outside_improvements(), [remote]);
    assert!(s.board().is_improvement_pillaged(a));
    assert!(!s.board().is_improvement_pillaged(b));
    assert_eq!(
        s.board()
            .mountain_changes()
            .filter_map(|(p, _, on)| (p == t).then_some(on))
            .collect::<Vec<_>>(),
        [true, false, true]
    );
}

#[test]
fn structural_damage_repair_and_raze_keep_the_surviving_neutral_sites() {
    let (mut s, city, ring) = settlement();
    let [remote] = sites(&s);
    let (a, b, t) = (ring[0], ring[1], ring[2]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (p, k) in [
        (remote, ImprovementKind::Fort),
        (a, ImprovementKind::Fort),
        (b, ImprovementKind::Airstrip),
        (t, ImprovementKind::MountainTunnel),
    ] {
        install(&mut w, p, k, CHINA);
        disasters::damage_structures(&mut w, p);
    }
    let board = w.state().board();
    assert!(board.is_improvement_pillaged(a) && board.is_improvement_pillaged(b));
    assert!(!board.is_improvement_pillaged(remote) && !board.is_improvement_pillaged(t));
    assert_eq!(combat::terrain_defense_bonus(w.state(), a), 0);
    let unit = spawn_unit(&mut w, CHINA, UnitKind::MilitaryEngineer, a, None);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::BuilderAction {
            builder: unit,
            action: BuilderAction::RepairImprovement,
        }),
    );
    assert_eq!(sim.state().units().get(unit).unwrap().charges, 2);
    assert_eq!(
        sim.state().board().improvement_order(CHINA),
        [remote, a, b, t]
    );
    assert_eq!(combat::terrain_defense_bonus(sim.state(), a), 4);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.remove_unit(unit);
    war(&mut w);
    let mut sim = assault(s, city, ring[5], ROME);
    assert!(sim.state().board().is_improvement_pillaged(b));
    let mut restored = [a, b, t];
    restored.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(sim.state().board().improvement_order(ROME), restored);
    replay(&mut sim, decide(city, CaptureDisposition::Raze));
    assert_eq!(sim.state().board().improvement_order(CHINA), [remote]);
    assert!(sim.state().board().improvement_order(ROME).is_empty());
    assert_eq!(combat::terrain_defense_bonus(sim.state(), a), 0);
    assert_eq!(
        sim.state().board().mountain_changes().last(),
        Some((t, ImprovementKind::MountainTunnel, false))
    );
}

#[test]
fn submergence_releases_remote_sight_and_preserves_the_other_site() {
    let mut s = duel();
    let [a, b, c] = sites(&s);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (p, k) in [
        (a, ImprovementKind::Fort),
        (b, ImprovementKind::Airstrip),
        (c, ImprovementKind::Fort),
    ] {
        install(&mut w, p, k, ROME);
        w.set_lowland(
            p,
            if p == b {
                Lowland::ThreeMeters
            } else {
                Lowland::OneMeter
            },
        );
    }
    climate::consume(&mut w, ROME, ResourceKind::Coal, 768, climate::Usage::Power);
    let mut sim = ready(s);
    for phase in 1..=4 {
        let mut copy = Simulator::from_snapshot(
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
        );
        for game in [&mut sim, &mut copy] {
            let mut w = game.world_mut();
            w.set_turn(300 + phase);
            climate::advance(&mut w);
        }
        assert_eq!(sim.state(), copy.state());
    }
    assert_eq!(sim.state().board().improvement_order(ROME), [b]);
    assert_eq!(sim.state().board().outside_improvements(), [b]);
    for p in [a, b, c] {
        assert_eq!(sim.state().board().is_submerged(p), p != b);
        assert_eq!(
            sim.state()
                .players()
                .get(ROME)
                .unwrap()
                .visible
                .contains(p.index()),
            p == b
        );
    }
}

#[test]
fn neutral_repairs_follow_the_builder_and_removal_follows_control() {
    let mut s = duel();
    let [fort, other] = sites(&s);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    war(&mut w);
    install(&mut w, fort, ImprovementKind::Fort, CHINA);
    install(&mut w, other, ImprovementKind::Airstrip, CHINA);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, fort, None);
    let builder = spawn_unit(&mut w, ROME, UnitKind::MilitaryEngineer, fort, None);
    let mut sim = ready(s);
    let work = |action| Command::Unit(UnitOrder::BuilderAction { builder, action });
    replay(&mut sim, Command::Combat(CombatOrder::Pillage { unit }));
    assert_eq!(combat::terrain_defense_bonus(sim.state(), fort), 0);
    assert!(
        sim.validate(ROME, &work(BuilderAction::RemoveImprovement))
            .is_err()
    );
    replay(&mut sim, work(BuilderAction::RepairImprovement));
    assert_eq!(sim.state().board().improvement_order(CHINA), [fort, other]);
    assert_eq!(combat::terrain_defense_bonus(sim.state(), fort), 4);
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 2);
    replay(&mut sim, Command::ForceEndTurn);
    assert_eq!(sim.state().board().improvement_order(ROME), [fort]);
    assert_eq!(sim.state().board().improvement_order(CHINA), [other]);
    assert_eq!(sim.state().units().get(unit).unwrap().fortified_turns, 0);
    for _ in 0..5 {
        if sim.state().active_player() == ROME {
            break;
        }
        replay(&mut sim, Command::ForceEndTurn);
    }
    replay(&mut sim, work(BuilderAction::RemoveImprovement));
    // Barbarian activation also built an outpost after the airstrip.
    let [camp] = sim.state().camps() else {
        panic!("expected one outpost after barbarian activation");
    };
    let b = sim.state().board();
    let owner = b.improvement_owner(camp.plot).unwrap();
    assert_eq!(b.improvement_order(CHINA), [other]);
    assert!(b.improvement_order(ROME).is_empty());
    assert_eq!(b.improvement_order(owner), [camp.plot]);
    assert_eq!(
        sim.state().players().get(owner).unwrap().kind,
        crate::state::PlayerKind::Barbarian
    );
    assert_eq!(combat::terrain_defense_bonus(sim.state(), fort), 0);
}

#[test]
fn first_built_strip_gets_the_last_center_slot_before_a_neutral_strip() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let c = s.cities().get(city).unwrap();
    let inside = *c
        .territory
        .iter()
        .find(|&&p| p != c.plot && s.board().is_passable_land(p))
        .unwrap();
    let b = s.board();
    let outside = b
        .geometry()
        .neighborhood(c.plot, 4)
        .find(|&p| {
            b.owner(p).is_none()
                && b.is_passable_land(p)
                && !b.has_camp(p)
                && !b.has_goody(p)
                && b.natural_wonder(p).is_none()
        })
        .unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for p in [inside, outside] {
        install(&mut w, p, ImprovementKind::Airstrip, CHINA);
        w.damage_improvement(p);
    }
    // Child creation order is deliberately the reverse of site order.
    let [second, first] = [outside, inside].map(|p| {
        let plane = spawn_unit(&mut w, CHINA, UnitKind::Fighter, p, None);
        w.base_aircraft(plane, Base::Airstrip(p));
        plane
    });
    let mut sim = ready(s);
    replay(&mut sim, Command::ForceEndTurn);
    assert_eq!(sim.state().flight(first).unwrap().base, Base::Center(city));
    assert!(sim.state().units().get(second).is_none());
    assert_eq!(
        sim.state().board().improvement_order(CHINA),
        [inside, outside]
    );
}

#[test]
fn city_transfer_gives_the_last_slot_to_the_center_patrol_before_its_strips() {
    let (mut s, city, ring) = settlement();
    let home = capital(&s, CHINA);
    let center = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    war(&mut w);
    install(&mut w, ring[0], ImprovementKind::Airstrip, CHINA);
    let bomber = spawn_unit(&mut w, CHINA, UnitKind::Bomber, ring[0], None);
    w.base_aircraft(bomber, Base::Airstrip(ring[0]));
    let patrol = spawn_unit(&mut w, CHINA, UnitKind::Fighter, center, None);
    w.base_aircraft(patrol, Base::Center(city));
    w.patrol(patrol, Some(ring[2]));
    let mut sim = assault(s, city, ring[5], ROME);
    assert_eq!(sim.state().flight(patrol).unwrap().base, Base::Center(home));
    assert_eq!(sim.state().flight(patrol).unwrap().patrol, None);
    assert!(sim.state().units().get(bomber).is_none());
    assert!(!sim.state().units_at(ring[2]).any(|u| u == patrol));
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    assert_eq!(sim.state().board().improvement_owner(ring[0]), Some(ROME));
}

#[test]
fn razing_can_relay_a_fighter_via_an_intact_city_strip_to_a_remote_strip() {
    let (mut s, city, ring) = settlement();
    let center = s.cities().get(city).unwrap().plot;
    let home = capital(&s, ROME);
    let b = s.board();
    let g = b.geometry();
    let (local, remote) = g
        .neighborhood(center, 17)
        .find_map(|p| {
            if g.distance(center, p) != 17
                || !b.is_passable_land(p)
                || b.owner(p).is_some()
                || b.has_camp(p)
                || b.has_goody(p)
                || b.natural_wonder(p).is_some()
            {
                return None;
            }
            ring.iter()
                .copied()
                .find(|&q| g.distance(q, p) == 16)
                .map(|q| (q, p))
        })
        .unwrap();
    let from = *ring.iter().find(|&&p| p != local).unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    war(&mut w);
    install(&mut w, local, ImprovementKind::Airstrip, CHINA);
    let mut s = assault(s, city, from, ROME).snapshot();
    let mut w = s.world_mut(&mut context);
    install(&mut w, remote, ImprovementKind::Airstrip, ROME);
    let capital_plot = w.state().cities().get(home).unwrap().plot;
    let guard = spawn_unit(&mut w, ROME, UnitKind::Bomber, capital_plot, None);
    w.base_aircraft(guard, Base::Center(home));
    let fighter = spawn_unit(&mut w, ROME, UnitKind::Fighter, center, None);
    w.base_aircraft(fighter, Base::Center(city));
    let mut sim = ready(s);
    replay(&mut sim, decide(city, CaptureDisposition::Raze));
    assert!(sim.state().board().improvement(local).is_none());
    assert_eq!(
        sim.state().flight(fighter).unwrap().base,
        Base::Airstrip(remote)
    );
    assert!(sim.state().units_at(remote).any(|u| u == fighter));
    assert!(sim.state().units().get(fighter).unwrap().movement.is_zero());
}
