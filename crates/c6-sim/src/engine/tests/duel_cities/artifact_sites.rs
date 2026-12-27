use super::*;
use crate::{
    Command,
    diplomacy::deals::Order,
    progression::{self, culture, works},
};
use c6_core::{PlotId, UnitId};
use c6_rules::{Era, Feature, Terrain, WorkKind};
use c6_state::{
    archaeology::{Artifact, Record, Source},
    diplomacy::Terms,
    works::{Slot, Venue, Work},
};

const BOLOGNA: PlayerId = PlayerId::new(3);

#[test]
fn battles_feed_separate_reveals_in_explored_fog() {
    let (r, ids) = stock_rules();
    let a = r.archaeology.unwrap();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    w.player_mut(ROME).unwrap().set_era(Era::Modern);
    w.player_mut(CHINA).unwrap().set_era(Era::Medieval);
    let mut targets = vec![];
    for (water, kind) in [(false, ids.warrior), (true, ids.galley)] {
        let b = w.state().board();
        let clear = |p: PlotId| {
            b.terrain(p).is_water() == water
                && (if water {
                    b.is_navigable_water(p) && b.feature(p) != Feature::Lake
                } else {
                    b.is_passable_land(p)
                })
                && b.natural_wonder(p).is_none()
                && b.resource(p).is_none()
                && b.owner(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        };
        let (plot, from) = (0..b.plot_count())
            .map(|i| PlotId::new(i as u32))
            .filter(|&p| clear(p))
            .find_map(|p| {
                b.geometry()
                    .neighborhood(p, 1)
                    .find(|&q| q != p && clear(q))
                    .map(|q| (p, q))
            })
            .unwrap();
        let attacker = spawn_unit(r, &mut w, ROME, kind, from, None);
        let target = spawn_unit(r, &mut w, CHINA, kind, plot, None);
        if water {
            w.edit_unit(target, |u| u.hp = 1);
        }
        let mut rt = SimRuntime::rebuild(w.state());
        visibility::refresh_all(r, &mut w, &mut rt);
        let order =
            combat::prepare_unit_attack(r, w.state(), &rt, ROME, attacker, AttackMode::Melee, plot)
                .unwrap();
        let result = combat::apply_unit_attack(r, &mut w, &rt, order);
        assert_eq!(result.defender_killed, water);
        let source = if water {
            Source::Shipwreck
        } else {
            Source::Battle
        };
        let record = Record {
            actor: ROME,
            opponent: Some((CHINA, Era::Medieval)),
            plot,
            era: Era::Modern,
            source,
        };
        assert_eq!(w.state().archaeology().moments.last(), Some(&record));
        targets.push(record);
    }
    w.set_met(ROME, BOLOGNA);
    w.add_envoys(ROME, BOLOGNA, 3);
    assert_eq!(w.state().suzerain(BOLOGNA), Some(ROME));
    for record in &targets {
        let plot = record.plot;
        let memory = visibility::snapshot_plot_for_player(r, w.state(), BOLOGNA, plot);
        w.update_player_sight(BOLOGNA, |p, _, _| {
            p.visible.remove(plot.index());
            p.discovered.insert(plot.index());
            p.remembered[plot.index()] = memory;
        });
    }
    for (i, (civic, resource)) in [(a.history, a.antiquity), (a.heritage, a.shipwreck)]
        .into_iter()
        .enumerate()
    {
        let mut expected = targets[i];
        let p = expected.plot;
        let mut memory = w.state().players().get(BOLOGNA).unwrap().remembered[p.index()];
        assert!(memory.resource.is_none());
        w.player_mut(ROME).unwrap().set_current_civic(Some(civic));
        assert_eq!(
            progression::credit_culture(r, &mut w, ROME, 1_000_000),
            Some(civic)
        );
        let s = w.state();
        expected.era = Era::Industrial;
        assert_eq!(s.archaeology().site(p), Some(expected));
        assert_eq!(expected.oldest(), Era::Medieval);
        assert_eq!(s.archaeology().sites.len(), [12, 16][i]);
        memory.resource = resource;
        assert_eq!(
            s.players().get(BOLOGNA).unwrap().remembered[p.index()],
            memory
        );
        assert!(
            s.players().get(CHINA).unwrap().remembered[p.index()]
                .resource
                .is_none()
        );
    }
    assert!(w.state().archaeology().moments.is_empty());
    assert_eq!(
        c6_rules::archaeology::priority(Terrain::Plains, Feature::GeothermalFissure),
        3
    );
}

fn work(w: &mut WorldMut<'_>, city: CityId, origin: PlayerId, kind: u8) -> Work {
    let slot = Slot {
        city,
        venue: Venue::Building(stock_rules().0.archaeology.unwrap().museum),
        index: w.state().cities().get(city).unwrap().works.len() as u8,
    };
    let site = Record {
        plot: PlotId::new(300 + u32::from(kind)),
        source: Source::Battle,
        actor: origin,
        opponent: Some((CHINA, Era::Classical)),
        era: Era::Ancient,
    };
    let work = Work {
        slot,
        artifact: Some(Artifact {
            kind,
            origin,
            site,
            turn: 1,
        }),
        creator: UnitId::NONE,
        authorship: None,
        relic: None,
        kind: WorkKind::Artifact,
        movable_on: 1,
    };
    w.edit_works(city, |v| v.push(work));
    work
}

fn switch(sim: Simulator, actor: PlayerId) -> Simulator {
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .set_active_player(actor);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

#[test]
fn temporary_theme_during_trade_inspires_then_return_and_conquest_preserve_origin() {
    let (r, _) = stock_rules();
    let a = r.archaeology.unwrap();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_met(ROME, CHINA);
    let rome = capital(w.state(), ROME);
    let china = capital(w.state(), CHINA);
    for city in [rome, china] {
        tourism::theater(&mut w, city);
        economy::create_building(r, &mut w, city, a.museum);
    }
    let x = work(&mut w, rome, BOLOGNA, 0);
    let y = work(&mut w, china, ROME, 1);
    work(&mut w, china, CHINA, 2);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let mut terms = Terms::default();
    terms.give.works.push(x.identity().unwrap());
    terms.request.works.push(y.identity().unwrap());
    sim.execute(ROME, Command::Deal(Order::Offer { to: CHINA, terms }))
        .unwrap();
    let mut sim = switch(sim, CHINA);
    sim.execute(CHINA, Command::Deal(Order::Accept { from: ROME }))
        .unwrap();
    let s = sim.state();
    assert!(
        s.players()
            .get(CHINA)
            .unwrap()
            .civic_boosts
            .contains(a.heritage.index())
    );
    assert_eq!(
        works::owner_output(r, s, s.cities().get(china).unwrap()).1,
        6
    );
    assert_eq!(s.cities().get(rome).unwrap().works[0].artifact, y.artifact);
    let mut sim = switch(sim, ROME);
    let mut terms = Terms::default();
    terms.give.works.push(y.identity().unwrap());
    sim.execute(ROME, Command::Deal(Order::Offer { to: CHINA, terms }))
        .unwrap();
    let mut sim = switch(sim, CHINA);
    sim.execute(CHINA, Command::Deal(Order::Accept { from: ROME }))
        .unwrap();
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    let museum = w.state().cities().get(china).unwrap();
    assert!(museum.works.contains(&y));
    assert_eq!(works::owner_output(r, w.state(), museum).0.culture, 1800);
    assert_eq!(culture::player_tourism_per_turn(r, w.state(), CHINA), 18);
    let before = museum.works.clone();
    w.set_war(ROME, CHINA, true);
    capture(&mut w, china, ROME);
    assert_eq!(w.state().cities().get(china).unwrap().works, before);
    assert_eq!(culture::player_tourism_per_turn(r, w.state(), ROME), 18);
    assert_eq!(culture::player_tourism_per_turn(r, w.state(), CHINA), 0);
}
