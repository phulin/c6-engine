use super::*;
use crate::progression::{credit_culture, culture::*, works};
use crate::state::{
    VictoryKind,
    great_people::Past,
    works::{Venue, Work},
};
use c6_core::PlotId;
use c6_core::{BuildingKind, CivicKind, TechKind, UnitKind};
use c6_rules::{
    GreatPersonClass, WorkKind,
    great_people::{IndividualId, individuals},
    works::{Artwork, Collection, Object},
};

pub(super) fn checkpoint(s: &GameState) -> Simulator {
    let state: GameState = serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap();
    assert_eq!(s, &state);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

pub(super) fn create(w: &mut WorldMut<'_>, plot: PlotId, person: IndividualId) -> Work {
    let r = stock_rules();
    let kind = r.great_people_units[person.definition().unwrap().class as usize].unwrap();
    let creator = spawn_unit(w, CHINA, kind, plot, None);
    let turn = w.state().turn();
    w.great_people_mut().past.push(Past {
        cost: 0,
        turn,
        person,
        recipient: Some((CHINA, creator)),
    });
    let work = works::creation(r, w.state(), CHINA, creator).unwrap();
    let order = works::Order::Create {
        creator,
        slot: work.slot,
    };
    let prepared = works::prepare(r, w.state(), CHINA, order).unwrap();
    works::apply(w, prepared);
    assert!(
        w.state()
            .cities()
            .get(work.slot.city)
            .unwrap()
            .works
            .contains(&work)
    );
    w.remove_unit(creator);
    work
}

pub(super) fn writer(w: &mut WorldMut<'_>, city: CityId) -> Work {
    let plot = w.state().cities().get(city).unwrap().plot;
    let person = individuals()
        .find(|(_, p)| p.class == GreatPersonClass::Writer)
        .unwrap()
        .0;
    create(w, plot, person)
}

#[test]
fn equal_visitor_and_domestic_counts_do_not_grant_dominance_or_victory() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    writer(&mut w, city);
    w.set_met(ROME, CHINA);
    w.player_mut(ROME).unwrap().set_lifetime_culture(20_000);
    w.player_mut(CHINA).unwrap().cumulative_tourism[ROME.index()] = 398;
    settle_tourism(&mut w, CHINA);
    let s = w.state();
    assert_eq!(visiting_tourists(s, CHINA), 1);
    assert_eq!(domestic_tourists(s, ROME), 1);
    assert!(
        !s.players()
            .get(CHINA)
            .unwrap()
            .tourism
            .dominant_over
            .contains(ROME.index())
    );
    assert_eq!(evaluate_culture_victory(s), None);
}

#[test]
fn activation_records_before_contact_and_resolves_foreign_visitors_at_next_major_start() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let work = writer(&mut w, city);
    assert_eq!(work.slot.venue, Venue::Building(BuildingKind::Palace));
    settle_tourism(&mut w, CHINA);
    let q = w.state().players().get(CHINA).unwrap();
    assert_eq!(q.cumulative_tourism[0], 0);
    assert_eq!(q.tourism.locations[0].lifetime, 2);
    w.set_met(ROME, CHINA);
    w.set_open_borders(ROME, CHINA, true);
    let roman = w.player_mut(ROME).unwrap();
    roman.set_lifetime_culture(9_999);
    roman.set_current_civic(Some(CivicKind::CodeOfLaws));
    credit_culture(&mut w, ROME, 1);
    assert_eq!(domestic_tourists(w.state(), ROME), 1);
    let q = w.player_mut(CHINA).unwrap();
    q.cumulative_tourism[0] = 397;
    q.tourism.from.resize(2, Default::default());
    q.tourism.from[0].fraction_q8 = 128;
    let mut sim = checkpoint(&s);
    let mut events = vec![];
    sim.finish_activation(ROME);
    events.extend(sim.runtime_mut().take_events());
    let notices = events
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                crate::GameEvent::CulturalDominanceNotice { .. }
                    | crate::GameEvent::CultureVictorySoon { .. }
            )
        })
        .collect::<Vec<_>>();
    let mut expected = vec![];
    for recipient in [CHINA, ROME] {
        expected.push(crate::GameEvent::CulturalDominanceNotice {
            recipient,
            dominant: CHINA,
            rival: ROME,
        });
    }
    for recipient in [CHINA, ROME] {
        expected.push(crate::GameEvent::CultureVictorySoon {
            recipient,
            contender: CHINA,
            turns: 0,
        });
    }
    assert_eq!(notices, expected);
    let state = sim.state();
    let q = state.players().get(CHINA).unwrap();
    assert_eq!(q.cumulative_tourism[0], 400);
    assert_eq!(q.tourism.from[0].fraction_q8, 0);
    let site = q.tourism.locations[0];
    assert_eq!(
        (site.plot, site.lifetime, site.visitors),
        (state.cities().get(city).unwrap().plot, 4, 1)
    );
    assert_eq!(domestic_tourists(state, ROME), 0);
    assert_eq!(visiting_tourists(state, CHINA), 1);
    assert!(q.tourism.dominant_over.contains(ROME.index()));
    assert!(state.victory().is_none());
    let mut sim = checkpoint(state);
    for _ in 0..sim.state().players().slot_count() {
        let actor = sim.state().active_player();
        assert!(sim.state().victory().is_none());
        sim.finish_activation(actor);
        if sim.state().active_player() == ROME {
            break;
        }
    }
    let victory = sim.state().victory().unwrap();
    assert_eq!(
        (victory.kind, victory.winner),
        (VictoryKind::Culture, CHINA)
    );
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

pub(super) fn theater(w: &mut WorldMut<'_>, city: CityId) -> PlotId {
    let c = w.state().cities().get(city).unwrap();
    let mut d = *w.state().districts().get(c.districts[0]).unwrap();
    d.kind = c6_core::DistrictKind::TheaterSquare;
    d.plot = c
        .territory
        .iter()
        .copied()
        .find(|&p| p != c.plot && w.state().board().is_passable_land(p))
        .unwrap();
    w.insert_district(d);
    economy::create_building(w, city, BuildingKind::Amphitheater);
    d.plot
}

#[test]
fn capture_keeps_themed_museum_but_destroys_palace_writing_before_transfer() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let plot = w.state().cities().get(city).unwrap().plot;
    let site = w
        .state()
        .board()
        .geometry()
        .neighborhood(plot, 6)
        .find(|&p| {
            let b = w.state().board();
            b.geometry().distance(plot, p) >= 4
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && b.owner(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
        })
        .unwrap();
    let settler = spawn_unit(&mut w, CHINA, UnitKind::Settler, site, None);
    let successor = lifecycle::apply_found_city(&mut w, CHINA, settler, site, String::new());
    let new_theater = theater(&mut w, successor);
    let original = writer(&mut w, city);
    let old_theater = theater(&mut w, city);
    let museum = r
        .buildings
        .iter()
        .find(|b| b.collection == Collection::Dedicated(WorkKind::Art))
        .unwrap()
        .kind;
    economy::create_building(&mut w, city, museum);
    for (person, _) in individuals()
        .filter(|(p, _)| p.works().first() == Some(&Object::Art(Artwork::Religious)))
        .take(3)
    {
        let work = create(&mut w, old_theater, person);
        assert_eq!(work.slot.venue, Venue::Building(museum));
    }
    assert_eq!(player_tourism_per_turn(r, w.state(), CHINA), 14);
    settle_tourism(&mut w, CHINA);
    w.set_met(ROME, CHINA);
    // Without combat destruction, the same work moves to the oldest
    // compatible collection of the previous owner's new capital.
    let mut peaceful = checkpoint(w.state()).snapshot();
    let mut changes = crate::SimRuntime::setup();
    lifecycle::ownership::transfer(
        &mut peaceful.world_with_rules(r, &mut changes),
        city,
        ROME,
        100,
    );
    let relocated = peaceful.cities().get(successor).unwrap().works[0];
    assert_eq!(relocated.authorship, original.authorship);
    assert_eq!(
        relocated.slot.venue,
        Venue::Building(BuildingKind::Amphitheater)
    );
    assert_eq!(peaceful.cities().get(successor).unwrap().owner, CHINA);
    assert_eq!(peaceful.cities().get(city).unwrap().works.len(), 3);
    w.set_war(ROME, CHINA, true);
    capture(&mut w, city, ROME);
    assert!(w.state().cities().get(successor).unwrap().works.is_empty());
    assert_eq!(player_tourism_per_turn(r, w.state(), CHINA), 0);
    let museum_city = w.state().cities().get(city).unwrap();
    assert_eq!(museum_city.works.len(), 3);
    assert_eq!(
        works::owner_output(r, w.state(), museum_city).0.culture,
        1800
    );
    assert_eq!(player_tourism_per_turn(r, w.state(), ROME), 12);
    for actor in [ROME, CHINA] {
        settle_tourism(&mut w, actor);
    }
    let sim = checkpoint(&s);
    let history = |owner, plot| {
        sim.state()
            .players()
            .get(owner)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|l| l.plot == plot)
            .unwrap()
            .lifetime
    };
    assert_eq!(history(ROME, old_theater), 12);
    assert_eq!(history(CHINA, old_theater), 12);
    assert!(
        !sim.state()
            .players()
            .get(CHINA)
            .unwrap()
            .tourism
            .locations
            .iter()
            .any(|l| l.plot == new_theater)
    );
    assert_eq!(history(CHINA, plot), 2);
}

#[test]
fn district_and_collection_round_separately_before_plot_distribution() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    writer(&mut w, city);
    economy::create_building(&mut w, city, BuildingKind::AncientWalls);
    economy::create_building(&mut w, city, BuildingKind::MedievalWalls);
    let conservation = r
        .civics
        .iter()
        .find(|c| c.key == "conservation")
        .unwrap()
        .kind;
    w.set_met(ROME, CHINA);
    w.player_mut(ROME).unwrap().set_lifetime_culture(200_000);
    let p = w.player_mut(CHINA).unwrap();
    p.civics.insert(conservation.index());
    p.techs.insert(TechKind::Computers.index());
    p.cumulative_tourism[0] = 1994;
    settle_tourism(&mut w, CHINA);
    let q = w.state().players().get(CHINA).unwrap();
    // The Palace and walls share one plot, but 2 * 1.25 and 3 * 1.25 round separately.
    assert_eq!(q.cumulative_tourism[0], 2000);
    assert_eq!(q.tourism.locations.len(), 1);
    assert_eq!(
        (
            q.tourism.locations[0].lifetime,
            q.tourism.locations[0].visitors
        ),
        (5, 5)
    );
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(TechKind::Printing.index());
    settle_tourism(&mut w, CHINA);
    let q = w.state().players().get(CHINA).unwrap();
    assert_eq!(q.cumulative_tourism[0], 2008);
    assert_eq!(q.tourism.locations[0].lifetime, 13);
}

#[test]
fn alliance_share_samples_at_application_and_preserves_q8_carry() {
    use crate::state::diplomacy::{Deal, Terms};
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let destination = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    writer(&mut w, city);
    w.set_met(ROME, CHINA);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        active: true,
        expires: 31,
        terms: Terms {
            alliance: Some(c6_rules::Alliance::Cultural),
            ..Default::default()
        },
    });
    w.set_alliance_points(ROME, CHINA, 960);
    w.add_trade_route(crate::state::TradeRoute {
        owner: CHINA,
        origin: city,
        destination,
        path: vec![],
        turns_remaining: 10,
        started_turn: 1,
        trader_unit: c6_core::UnitId::NONE,
    });
    assert_eq!(trade_tourism_q8(r, w.state(), ROME), [0]);
    settle_tourism(&mut w, ROME);
    assert_eq!(trade_tourism_q8(r, w.state(), ROME), [102]);
    w.player_mut(CHINA)
        .unwrap()
        .techs
        .insert(TechKind::Printing.index());
    assert_eq!(
        trade_tourism_q8(r, checkpoint(w.state()).state(), ROME),
        [102]
    );
    settle_tourism(&mut w, ROME);
    assert_eq!(trade_tourism_q8(r, w.state(), ROME), [204]);
    let p = w.state().players().get(ROME).unwrap();
    assert_eq!(
        (p.cumulative_tourism[1], p.tourism.from[1].fraction_q8),
        (1, 50)
    );
    assert!(p.tourism.locations.is_empty());
}

#[test]
fn recaptured_palace_row_receives_imports_but_martyr_needs_a_physical_building() {
    use crate::state::works::Slot;
    use c6_core::UnitId;
    let r = stock_rules();
    let mut s = duel();
    let original = capital(&s, CHINA);
    let plot = s.cities().get(original).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let site = PlotId::new(498);
    let settler = spawn_unit(&mut w, CHINA, UnitKind::Settler, site, None);
    let next = lifecycle::apply_found_city(&mut w, CHINA, settler, site, String::new());
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    works::relic(
        &mut w,
        CHINA,
        UnitId::NONE,
        crate::state::works::RelicSource::Unspecified,
    );
    let first = w.state().cities().get(original).unwrap().works[0];
    // Noncombat loss leaves an empty Palace collection behind. A
    // subsequent combat recapture finds no physical Palace to destroy.
    lifecycle::ownership::transfer(&mut w, original, ROME, 100);
    assert_eq!(w.state().cities().get(original).unwrap().owner, ROME);
    assert_eq!(
        w.state().cities().get(next).unwrap().works[0].relic,
        first.relic
    );
    assert!(w.state().cities().get(original).unwrap().works.is_empty());
    capture(&mut w, original, CHINA);
    let mut s = checkpoint(w.state()).snapshot();
    let mut w = s.world_mut(&mut context);
    assert_eq!(
        w.state().players().get(CHINA).unwrap().cities,
        [next, original]
    );
    assert_eq!(works::relic_slot(r, w.state(), CHINA, plot), None);
    let old = Slot {
        city: original,
        venue: Venue::Building(BuildingKind::Palace),
        index: 0,
    };
    let c = w.state().cities().get(original).unwrap();
    assert!(!c.has_building(BuildingKind::Palace));
    assert_eq!(works::vacancy(r, w.state(), c, first), Some(old));
    let from = w.state().cities().get(next).unwrap().works[0].slot;
    let order = works::Order::Move { from, to: old };
    let prepared = works::prepare(r, w.state(), CHINA, order).unwrap();
    works::apply(&mut w, prepared);
    assert_eq!(works::relic_slot(r, w.state(), CHINA, plot), Some(from));
    works::relic(
        &mut w,
        CHINA,
        UnitId::NONE,
        crate::state::works::RelicSource::Unspecified,
    );
    settle_tourism(&mut w, CHINA);
    let q = w.state().players().get(CHINA).unwrap();
    let history = q
        .tourism
        .locations
        .iter()
        .map(|row| (row.plot, row.lifetime))
        .collect::<Vec<_>>();
    assert_eq!(history, [(PlotId::NONE, 8), (site, 8)]);
    assert_eq!(player_tourism_per_turn(r, w.state(), CHINA), 16);
    // After the occupation ends, the recaptured city can be the seat again.
    w.end_war(ROME, CHINA, true);
    lifecycle::ownership::reset_occupation(&mut w, ROME, Some(CHINA));
    // A further capital loss appends another Palace collection in the
    // recaptured city. AddGreatWork can use the second row independently.
    lifecycle::ownership::transfer(&mut w, next, ROME, 100);
    let c = w.state().cities().get(original).unwrap();
    assert_eq!(capital(w.state(), CHINA), original);
    assert_eq!(c.works.len(), 2);
    assert_eq!(c.works[1].slot, Slot { index: 1, ..old });
    assert_eq!(
        works::city_slots(r, w.state(), c).collect::<Vec<_>>(),
        [old]
    );
    assert_eq!(works::owner_output(r, w.state(), c).0.faith, 1600);
    assert_eq!(player_tourism_per_turn(r, w.state(), CHINA), 32);
    let sim = checkpoint(w.state());
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
mod buildings;

#[test]
fn domestic_sample_precedes_civic_progress_even_without_tourism() {
    use crate::engine::turn::income::opening_income;
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let p = w.player_mut(ROME).unwrap();
    p.set_lifetime_culture(19_999);
    p.set_current_civic(Some(CivicKind::CodeOfLaws));
    p.set_culture_overflow(100);

    opening_income(&mut w, ROME, &mut vec![], crate::Activation::Live);
    assert_eq!(
        w.state().players().get(ROME).unwrap().tourism.last_domestic,
        1
    );
    assert_eq!(domestic_tourists(w.state(), ROME), 2);
}

#[test]
fn victory_warnings_use_the_ten_turn_boundary_and_repeat_on_ties() {
    use crate::GameEvent;
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(ROME, CHINA);
    // Two visitors, one last turn. With steady domestic counts of
    // eleven or ten, the estimated time is eleven or ten respectively.
    w.player_mut(CHINA).unwrap().cumulative_tourism[ROME.index()] = 800;
    for (domestic, estimate) in [(11, 11), (10, 10), (2, 10)] {
        w.player_mut(ROME)
            .unwrap()
            .set_lifetime_culture(i64::from(domestic + 2) * 10_000);
        w.player_mut(ROME).unwrap().tourism.last_domestic = domestic;
        w.player_mut(CHINA).unwrap().tourism.last_visitors = 1;
        let mut events = vec![];
        settle_with_notices(&mut w, CHINA);
        events.extend(w.runtime_mut().take_events());
        assert_eq!(
            turns_until_culture_victory(w.state(), CHINA),
            Some(estimate)
        );
        if estimate > 10 {
            assert!(events.is_empty());
        } else {
            assert_eq!(
                events,
                [CHINA, ROME].map(|recipient| GameEvent::CultureVictorySoon {
                    recipient,
                    contender: CHINA,
                    turns: 10
                })
            );
        }
    }
    let options = w.state().victory_options();
    w.set_victory_options(crate::state::VictoryOptions {
        culture: false,
        ..options
    });
    w.player_mut(ROME).unwrap().set_lifetime_culture(30_000);
    let mut events = vec![];
    settle_with_notices(&mut w, CHINA);
    events.extend(w.runtime_mut().take_events());
    assert_eq!(
        events,
        [CHINA, ROME].map(|recipient| GameEvent::CulturalDominanceNotice {
            recipient,
            dominant: CHINA,
            rival: ROME
        })
    );
    w.set_victory_options(options);
    w.set_victory(evaluate_culture_victory(w.state()).unwrap());
    events.clear();
    settle_with_notices(&mut w, CHINA);
    events.extend(w.runtime_mut().take_events());
    assert!(events.is_empty());
}
