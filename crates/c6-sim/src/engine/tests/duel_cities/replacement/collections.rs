//! Duel campaigns with late-game buildings staged on the opening map.
use super::*;
use crate::state::{
    archaeology::{Artifact, Record, Source},
    espionage::Mission,
    works::{Slot, Venue, Work},
};
use crate::{CultureOrder, espionage, progression::archaeology};
use c6_core::StockRng;
use c6_core::{BeliefId, UnitKind};
use c6_rules::{Era, WorkKind};

const BOLOGNA: PlayerId = PlayerId::new(3);

fn second(w: &mut WorldMut<'_>) -> CityId {
    let plot = PlotId::new(498);
    let settler = spawn_unit(w, CHINA, UnitKind::Settler, plot, None);
    lifecycle::apply_found_city(w, CHINA, settler, plot, String::new())
}

#[test]
fn captured_holy_city_matches_the_founders_second_city_until_the_slot_is_recycled() {
    let r = stock_rules();
    let mut s = duel();
    let holy = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let next = second(&mut w);
    let c = w.state().cities().get(next).unwrap();
    let mut d = *w.state().districts().get(c.districts[0]).unwrap();
    d.plot = c.territory.iter().copied().find(|&p| p != c.plot).unwrap();
    d.kind = c6_core::DistrictKind::HolySite;
    w.insert_district(d);
    let faith = w.insert_religion(crate::state::Religion {
        id: c6_core::ReligionId::NONE,
        founder: CHINA,
        holy_city: holy,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    });
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), holy), Some(8));
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), next), Some(0));
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    let plot = w.state().cities().get(holy).unwrap().plot;
    let b = w.state().board();
    let from = b
        .geometry()
        .neighborhood(plot, 1)
        .find(|&p| {
            p != plot
                && b.is_passable_land(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, from, None);
    w.edit_city(holy, |c| c.hp = 1);
    let mut sim = ready(s);
    replay(&mut sim, attack(unit, plot));
    if sim.state().pending_capture().is_some() {
        replay(&mut sim, decide(holy, CaptureDisposition::Keep));
    }
    let s = sim.state();
    assert_eq!(s.religions().get(faith).unwrap().holy_city, holy);
    assert_eq!(s.cities().get(holy).unwrap().owner, ROME);
    assert_eq!(culture::city_tourism_per_turn(r, s, holy), Some(0));
    assert_eq!(culture::city_tourism_per_turn(r, s, next), Some(8));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    culture::settle_tourism(&mut w, CHINA);
    let history = &w.state().players().get(CHINA).unwrap().tourism.locations;
    assert_eq!((history[0].plot, history[0].lifetime), (d.plot, 8));
    // Reacquisition restores the holy city at the original coordinates.
    // The next loss reuses Rome's second slot with a higher serial.
    lifecycle::ownership::transfer(&mut w, holy, CHINA, 100);
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), holy), Some(8));
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), next), Some(0));
    lifecycle::ownership::transfer(&mut w, holy, ROME, 100);
    let saved = super::super::tourism::checkpoint(w.state());
    assert_eq!(culture::player_tourism_per_turn(r, saved.state(), CHINA), 0);
    assert_eq!(culture::player_tourism_per_turn(r, saved.state(), ROME), 0);
}

fn museum(w: &mut WorldMut<'_>, city: CityId) -> PlotId {
    let r = stock_rules();
    let plot = tourism::theater(w, city);
    economy::create_building(w, city, r.archaeology.unwrap().museum);
    plot
}

fn record(plot: PlotId, actor: PlayerId) -> Record {
    Record {
        actor,
        plot,
        opponent: None,
        source: Source::Battle,
        era: Era::Ancient,
    }
}

fn exhibit(w: &mut WorldMut<'_>, city: CityId, origin: PlayerId, kind: u8) -> Work {
    let venue = Venue::Building(stock_rules().archaeology.unwrap().museum);
    let index = w.state().cities().get(city).unwrap().works.len() as u8;
    let work = Work {
        creator: UnitId::NONE,
        kind: WorkKind::Artifact,
        slot: Slot { city, venue, index },
        movable_on: 1,
        relic: None,
        authorship: None,
        artifact: Some(Artifact {
            origin,
            kind,
            turn: 1,
            site: record(PlotId::new(300 + u32::from(kind)), origin),
        }),
    };
    w.edit_works(city, |v| v.push(work));
    work
}

#[test]
fn simultaneous_digs_use_recycled_unit_order_and_only_the_full_museum_retires_its_excavator() {
    let r = stock_rules();
    let a = r.archaeology.unwrap();
    let mut s = duel();
    let first = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let next = second(&mut w);
    w.set_active_player(CHINA);
    let p = museum(&mut w, first);
    let q = museum(&mut w, next);
    let x = exhibit(&mut w, next, CHINA, 0);
    exhibit(&mut w, next, ROME, 1);
    let reserved = spawn_unit(&mut w, CHINA, UnitKind::Scout, p, None);
    let older = spawn_unit(&mut w, CHINA, a.archaeologist, p, None);
    w.remove_unit(reserved);
    let newer = spawn_unit(&mut w, CHINA, a.archaeologist, q, None);
    for (unit, city, plot, actor) in [(older, first, p, ROME), (newer, next, q, BOLOGNA)] {
        archaeology::assign(&mut w, city, a.archaeologist, unit);
        w.set_resource(plot, a.antiquity);
        w.archaeology_mut().sites.push(record(plot, actor));
    }
    let mut sim = ready(s);
    for unit in [older, newer] {
        replay(
            &mut sim,
            Command::Culture(CultureOrder::ExtractArtifact { unit }),
        );
    }
    assert_eq!(
        archaeology::pending(sim.state(), CHINA).unwrap().unit,
        newer
    );
    let choose = |player| Command::Culture(CultureOrder::ChooseArtifactPlayer { player });
    assert!(sim.validate(CHINA, &choose(ROME)).is_err());
    replay(&mut sim, choose(BOLOGNA));
    assert!(sim.state().units().get(newer).is_none());
    assert_eq!(
        culture::city_tourism_per_turn(r, sim.state(), next),
        Some(18)
    );
    replay(&mut sim, choose(ROME));
    assert!(sim.state().units().get(older).is_some());
    let to = sim.state().cities().get(first).unwrap().works[0].slot;
    let swap = Command::GreatWork(works::Order::Move { from: x.slot, to });
    assert!(sim.validate(CHINA, &swap).is_err());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    exhibit(&mut w, first, ROME, 2);
    exhibit(&mut w, first, BOLOGNA, 3);
    let mut sim = ready(s);
    replay(&mut sim, swap);
    assert_eq!(
        culture::city_tourism_per_turn(r, sim.state(), first),
        Some(18)
    );
    assert_eq!(
        culture::city_tourism_per_turn(r, sim.state(), next),
        Some(9)
    );
    assert_eq!(culture::player_tourism_per_turn(r, sim.state(), CHINA), 27);
}

fn complete_mission(sim: &Simulator) -> Simulator {
    let mut s = sim.snapshot();
    let completes = s.players().get(ROME).unwrap().espionage.spies[0]
        .unwrap()
        .station
        .unwrap()
        .assignment
        .unwrap()
        .completes;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(completes);
    w.set_gameplay_rng(
        (0..)
            .map(StockRng::from_seed)
            .find(|&rng| rng.clone().below(216) == 215)
            .unwrap(),
    );
    espionage::settle(&mut w, ROME);
    ready(s)
}

#[test]
fn artifact_heist_rethemes_both_cities_then_conquest_keeps_display_and_visitors_separate() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = second(&mut w);
    w.set_met(ROME, CHINA);
    let home_plot = museum(&mut w, home);
    let target_plot = museum(&mut w, city);
    exhibit(&mut w, home, ROME, 0);
    exhibit(&mut w, home, CHINA, 1);
    let prize = exhibit(&mut w, city, BOLOGNA, 2);
    exhibit(&mut w, city, ROME, 3);
    exhibit(&mut w, city, CHINA, 4);
    w.edit_works(city, |v| v.reverse());
    w.edit_player_facts(ROME, |facts| {
        facts
            .civics
            .insert(c6_core::CivicKind::DiplomaticService.index())
    });
    visibility::survey_world(&mut w, ROME);
    economy::complete_item(&mut w, home, ProductionItem::Unit(UnitKind::Spy));
    culture::settle_tourism(&mut w, CHINA);
    assert_eq!(culture::player_tourism_per_turn(r, w.state(), CHINA), 18);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Espionage(espionage::Order::Dispatch { spy: 0, city }),
    );
    let mut sim = complete_mission(&sim);
    replay(
        &mut sim,
        Command::Espionage(espionage::Order::Operate {
            spy: 0,
            mission: Mission::GreatWorkHeist,
        }),
    );
    let after = complete_mission(&sim);
    assert_eq!(complete_mission(&sim).state(), after.state());
    let s = after.state();
    let stolen = s.cities().get(home).unwrap().works[2];
    assert_eq!(stolen.identity(), prize.identity());
    assert_eq!(stolen.slot.index, 2);
    assert_eq!(culture::player_tourism_per_turn(r, s, ROME), 18);
    assert_eq!(culture::player_tourism_per_turn(r, s, CHINA), 6);
    assert!(
        s.players()
            .get(ROME)
            .unwrap()
            .civic_boosts
            .contains(r.archaeology.unwrap().heritage.index())
    );
    let mut s = after.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_war(ROME, CHINA, true);
    capture(&mut w, city, ROME);
    w.edit_player(CHINA, |player| player.set_lifetime_culture(10_000));
    w.edit_player(ROME, |player| player.cumulative_tourism[1] = 376);
    culture::settle_tourism(&mut w, ROME);
    let s = w.state();
    let history = |owner, plot| {
        s.players()
            .get(owner)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|row| row.plot == plot)
            .unwrap()
            .lifetime
    };
    assert_eq!(history(CHINA, target_plot), 18);
    assert_eq!(history(ROME, target_plot), 6);
    assert_eq!(history(ROME, home_plot), 18);
    assert_eq!(culture::visiting_tourists(s, ROME), 1);
    assert_eq!(culture::evaluate_culture_victory(s).unwrap().winner, ROME);
}

#[test]
fn copied_museum_rows_share_one_theme_and_only_the_first_row_is_addressable() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    museum(&mut w, city);
    let first = exhibit(&mut w, city, CHINA, 0);
    exhibit(&mut w, city, ROME, 1);
    exhibit(&mut w, city, BOLOGNA, 2);
    let venue = first.slot.venue;
    let output = |s: &GameState| {
        let (y, t) = works::owner_output(r, s, s.cities().get(city).unwrap());
        (y.culture, t)
    };
    assert_eq!(output(w.state()), (1800, 18));
    // Synthetic copy of a collection row, as on a Palace rebuild.
    // Even one open slot prevents the normal manual museum theme.
    w.edit_city(city, |c| c.venues.push(venue));
    assert_eq!(output(w.state()), (1800, 18));
    assert!(!works::themed(
        r,
        w.state().cities().get(city).unwrap(),
        venue
    ));
    let hidden = exhibit(&mut w, city, ROME, 3);
    exhibit(&mut w, city, PlayerId::NONE, 4);
    exhibit(&mut w, city, PlayerId::NONE, 0);
    assert_eq!(output(w.state()), (3600, 36));
    let swap = Command::GreatWork(works::Order::Move {
        from: hidden.slot,
        to: first.slot,
    });
    assert!(ready(w.state().clone()).validate(ROME, &swap).is_err());
    // NO_PLAYER entries are exempt from the unique-civilization test.
    w.edit_works(city, |v| {
        v[3].artifact.as_mut().unwrap().origin = PlayerId::new(2)
    });
    // Each row doubles the running yield, then each collection queries
    // that total. Tourism doubles once per slot in each query.
    assert_eq!(output(w.state()), (10800, 72));
}
