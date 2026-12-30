use super::*;
use crate::state::{
    archaeology::{Artifact, Record, Source},
    diplomacy::Terms,
    works::{Slot, Venue, Work},
};
use crate::{
    Command,
    diplomacy::deals::Order,
    progression::{self, culture, works},
};
use c6_core::{DistrictKind, UnitKind};
use c6_core::{PlotId, UnitId};
use c6_rules::{Era, Feature, Terrain, WorkKind};

const BOLOGNA: PlayerId = PlayerId::new(3);

#[test]
fn battles_feed_separate_reveals_in_explored_fog() {
    let r = stock_rules();
    let a = r.archaeology.unwrap();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    w.player_mut(ROME).unwrap().set_era(Era::Modern);
    w.player_mut(CHINA).unwrap().set_era(Era::Medieval);
    let mut targets = vec![];
    for (water, kind) in [(false, UnitKind::Warrior), (true, UnitKind::Galley)] {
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
        let attacker = spawn_unit(&mut w, ROME, kind, from, None);
        let target = spawn_unit(&mut w, CHINA, kind, plot, None);
        if water {
            w.edit_unit(target, |u| u.hp = 1);
        }
        let rt = SimRuntime::rebuild(w.state());
        visibility::refresh_all(&mut w);
        let order = combat::prepare_unit_attack(
            crate::World::from_parts(r, w.state(), &rt),
            ROME,
            attacker,
            AttackMode::Melee,
            plot,
        )
        .unwrap();
        let result = combat::apply_unit_attack(&mut w, order);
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
            progression::credit_culture(&mut w, ROME, 1_000_000),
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
        venue: Venue::Building(stock_rules().archaeology.unwrap().museum),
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
        .world_mut(&mut crate::SimRuntime::setup())
        .set_active_player(actor);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

#[test]
fn temporary_theme_during_trade_inspires_then_return_and_conquest_preserve_origin() {
    let r = stock_rules();
    let a = r.archaeology.unwrap();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(ROME, CHINA);
    let rome = capital(w.state(), ROME);
    let china = capital(w.state(), CHINA);
    for city in [rome, china] {
        tourism::theater(&mut w, city);
        economy::create_building(&mut w, city, a.museum);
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
    let mut w = s.world_mut(&mut context);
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

#[test]
fn plaza_collection_survives_transfer_without_a_new_relic_or_extraction_award() {
    use crate::state::Report;
    use c6_rules::Dedication::{PenBrushAndVoice, WishYouWereHere};
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let museum = r.archaeology.unwrap().museum;
    let gallery = r
        .buildings
        .iter()
        .find(|d| d.district == DistrictKind::Government && d.work_slots == 4)
        .unwrap()
        .kind;
    let theater = tourism::theater(&mut w, city);
    economy::create_building(&mut w, city, museum);
    for (kind, origin) in [(0, ROME), (1, CHINA), (2, BOLOGNA)] {
        work(&mut w, city, origin, kind);
    }
    let c = w.state().cities().get(city).unwrap();
    let mut d = *w.state().districts().get(c.districts[0]).unwrap();
    d.plot = c
        .territory
        .iter()
        .copied()
        .find(|&p| p != c.plot && p != theater && w.state().board().is_passable_land(p))
        .unwrap();
    d.kind = DistrictKind::Government;
    w.insert_district(d);
    economy::create_building(&mut w, city, gallery);
    let apostle = spawn_unit(&mut w, CHINA, UnitKind::Apostle, d.plot, None);
    works::relic(
        &mut w,
        CHINA,
        apostle,
        crate::state::works::RelicSource::ReligiousUnit,
    );
    let relic = w.state().cities().get(city).unwrap().works[3];
    assert_eq!(relic.slot.venue, Venue::Building(gallery));
    w.remove_unit(apostle);
    w.edit_age(ROME, |a| {
        a.dedications.insert(PenBrushAndVoice as usize);
        a.dedications.insert(WishYouWereHere as usize);
    });
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    capture(&mut w, city, ROME);
    let s: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let c = s.cities().get(city).unwrap();
    assert!(!c.has_building(gallery));
    assert!(c.works.contains(&relic));
    assert!(works::themed(r, c, Venue::Building(museum)));
    assert_eq!(works::owner_output(r, &s, c).0.faith, 400);
    assert_eq!(culture::city_tourism_per_turn(r, &s, city), Some(26));
    assert_eq!(
        works::relic_slot(r, &s, ROME, d.plot).unwrap().city,
        capital(&s, ROME)
    );
    assert!(
        !s.players()
            .get(ROME)
            .unwrap()
            .civic_boosts
            .contains(r.archaeology.unwrap().heritage.index())
    );
    let prizes = context
        .reports()
        .progress
        .as_slice()
        .iter()
        .filter_map(|d| match d {
            Report::EraScoreAwarded {
                player: ROME,
                dedication: Some(d),
                ..
            } => Some(*d),
            _ => None,
        })
        .collect::<Vec<_>>();
    // Each inspiration also scores. Only the surviving Amphitheater
    // and Archaeological Museum grant construction awards.
    let inspirations = context
        .reports()
        .progress
        .as_slice()
        .iter()
        .filter(|d| {
            matches!(
                d,
                Report::ResearchBoosted {
                    player: ROME,
                    reward: c6_rules::boosts::Reward::Inspiration(_),
                    ..
                }
            )
        })
        .count();
    assert_eq!(prizes, vec![PenBrushAndVoice; inspirations + 2]);
}

#[test]
fn artifact_theme_compares_work_definitions_even_without_distinct_site_records() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    tourism::theater(&mut w, city);
    economy::create_building(&mut w, city, r.archaeology.unwrap().museum);
    // Use the same recorded event era for every site. The displayed
    // artifacts straddle the Ancient/Classical definition boundary.
    work(&mut w, city, ROME, 3);
    work(&mut w, city, CHINA, 4);
    work(&mut w, city, BOLOGNA, 5);
    let output = |s: &GameState| {
        let (y, t) = crate::progression::works::owner_output(r, s, s.cities().get(city).unwrap());
        (y.culture, t)
    };
    assert_eq!(output(w.state()), (900, 9));
    w.edit_works(city, |v| v[2].artifact.as_mut().unwrap().kind = 2);
    assert_eq!(output(w.state()), (1800, 18));
    w.edit_works(city, |v| {
        v[2].artifact.as_mut().unwrap().site.era = Era::Industrial
    });
    assert_eq!(output(w.state()), (1800, 18));
}
