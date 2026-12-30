use super::*;
use crate::progression::culture::*;
use c6_core::BeliefId;
use c6_rules::{GreatPersonClass, great_people::individuals};

#[test]
fn music_and_holy_city_keep_earning_after_the_last_trader_is_recalled() {
    let r = stock_rules();
    let (mut s, rome, port, _, trader) = crossing();
    let city = capital(&s, CHINA);
    let plot = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    for (founder, holy_city, founder_belief, follower_belief) in [
        (ROME, rome, BeliefId::Tithe, BeliefId::WorkEthic),
        (
            CHINA,
            city,
            r.beliefs
                .iter()
                .find(|b| b.key == "cross_cultural_dialogue")
                .unwrap()
                .id,
            BeliefId::ChoralMusic,
        ),
    ] {
        w.insert_religion(crate::state::Religion {
            id: c6_core::ReligionId::NONE,
            founder,
            holy_city,
            founder_belief,
            follower_belief,
            worship: None,
            enhancer: None,
        });
    }
    let person = individuals()
        .find(|(_, p)| p.class == GreatPersonClass::Musician)
        .unwrap()
        .0;
    super::super::tourism::create(&mut w, plot, person);
    let enlightenment = r
        .civics
        .iter()
        .find(|c| c.key == "the_enlightenment")
        .unwrap()
        .kind;
    w.player_mut(ROME).unwrap().insert_civic(enlightenment);
    w.player_mut(ROME).unwrap().set_lifetime_culture(10_000);
    policy(&mut w, CHINA, "satellite_broadcasts");
    policy(&mut w, CHINA, "online_communities");
    policy(&mut w, ROME, "future_counter_culture");
    w.player_mut(CHINA).unwrap().cumulative_tourism_mut()[0] = 364;
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    // Satellite Broadcasts triples music. The Enlightenment and a
    // different majority faith each halve only the holy city's eight.
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_open_borders(ROME, CHINA, true);
    assert_eq!(city_tourism_per_turn(r, w.state(), city), Some(20));
    assert_eq!(
        trade_tourism_q8(r, w.state(), CHINA),
        [14 * 180 * 256 / 100]
    );
    settle_tourism(&mut w, CHINA);
    let q = w.state().players().get(CHINA).unwrap();
    assert_eq!(
        (q.cumulative_tourism[0], q.tourism.from[0].fraction_q8),
        (389, 51)
    );
    assert_eq!(visiting_tourists(w.state(), CHINA), 0);
    let mut sim = checkpoint(w.state());
    sim.execute(
        ROME,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: CHINA }),
    )
    .unwrap();
    assert!(trade_tourism_q8(r, sim.state(), CHINA).is_empty());
    assert!(!sim.state().diplomacy().has_open_borders(ROME, CHINA));
    let mut sim = checkpoint(sim.state());
    sim.finish_activation(ROME, &mut Vec::new());
    let s = sim.state();
    let q = s.players().get(CHINA).unwrap();
    // War removes the route and access. The defensive card still applies.
    assert_eq!(
        (q.cumulative_tourism[0], q.tourism.from[0].fraction_q8),
        (400, 102)
    );
    assert_eq!(visiting_tourists(s, CHINA), 1);
    assert_eq!(domestic_tourists(s, ROME), 0);
    assert_eq!(q.tourism.locations[0].lifetime, 24);
    assert_eq!(q.tourism.locations[0].visitors, 1);
    assert!(s.victory().is_none());
    let mut sim = checkpoint(s);
    for _ in 0..s.players().slot_count() {
        sim.finish_activation(sim.state().active_player(), &mut Vec::new());
        if sim.state().victory().is_some() {
            break;
        }
    }
    let victory = sim.state().victory().unwrap();
    assert_eq!(
        (victory.winner, victory.kind),
        (CHINA, crate::state::VictoryKind::Culture)
    );
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
