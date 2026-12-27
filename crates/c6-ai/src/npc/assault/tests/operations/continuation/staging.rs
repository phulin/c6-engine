use super::*;
use c6_rules::Terrain;

#[test]
fn duel_coastal_team_stages_on_water_and_survives_a_backup_switch() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, spare) = two_cities(&start, actor);
        let old = force(&npc, actor).unwrap().clone();
        let target = old.proposal.plot;
        let home = old.proposal.rally;
        let g = sim.state().board().geometry();
        let water = g
            .neighborhood(target, 1)
            .filter(|&p| {
                p != target
                    && !sim.state().board().has_structure(p)
                    && !sim.state().units().iter().any(|(_, u)| u.plot == p)
            })
            .max_by_key(|&p| g.distance(home, p))
            .unwrap();
        let mut ship = UnitId::NONE;
        let coastal = edit(&sim, |w| {
            w.set_turn(sim.state().turn() + 1);
            w.set_terrain(water, Terrain::Coast, false);
            let mut galley = *sim.state().units().get(old.units[0]).unwrap();
            galley.kind = sim.stock_ids().galley;
            galley.plot = water;
            ship = w.spawn_unit(galley);
            let mut rt = c6_sim::SimRuntime::rebuild(w.state());
            c6_sim::visibility::refresh_all(sim.rules(), w, &mut rt);
        });
        // Reopen the launch bid after the coast is revealed. The existing
        // controller cannot acquire an additional team on its own.
        let seat = npc.state.seat_mut(actor);
        seat.operations.clear();
        let p = old.proposal;
        observe(&mut npc, &coastal);
        npc.state.seat_mut(actor).city_targets.proposal = Some(p);
        allocate(&mut npc, &coastal, &[]);
        let f = force(&npc, actor).unwrap();
        assert!(f.units.contains(&ship), "{actor:?} ship={ship:?} {f:?}");
        let naval = f.naval_rally.unwrap();
        assert!(
            coastal.state().board().terrain(naval).is_water(),
            "{actor:?} water={water:?} {f:?}"
        );
        assert!(g.distance(naval, target) <= 3);
        assert_ne!(naval, f.land_rally);
        let mut restored = resume(&npc);
        let changed = edit(&coastal, |w| {
            w.set_turn(coastal.state().turn() + 1);
            w.transfer_city(p.target, QIN);
        });
        for driver in [&mut npc, &mut restored] {
            observe(driver, &changed);
            let v = PlayerView::from_simulator(&changed, actor).unwrap();
            driver.state.seat_mut(actor).check_assaults(&v);
            let team = force(driver, actor).unwrap();
            assert_eq!(team.proposal.target, spare);
            assert_eq!((team.land_rally, team.naval_rally), (target, Some(target)));
            assert!(team.units.contains(&ship));
        }
        assert_eq!(npc.state(), restored.state());
    }
}

#[test]
fn duel_pending_bid_expires_with_the_recruiting_city_component() {
    let start = duel();
    for actor in [PlayerId::new(2), PlayerId::new(3)] {
        let (mut npc, sim, _) = war(&start, actor);
        let home = sim.state().players().get(actor).unwrap().capital;
        let transfer = edit(&sim, |w| {
            w.transfer_city(home, QIN);
            w.transfer_city(home, actor);
        });
        assert!(observe(&mut npc, &transfer).proposal().is_none());
        let mut replay = resume(&npc);
        allocate(&mut replay, &transfer, &[]);
        assert!(force(&replay, actor).is_none());
    }
}
