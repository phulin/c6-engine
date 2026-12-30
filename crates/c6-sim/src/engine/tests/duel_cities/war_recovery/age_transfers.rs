//! City::Manager dispatches construction, restored population, then faith.
use super::*;
use crate::{ProgressionOrder, lifecycle::ownership::transfer, progression::ages};
use c6_rules::{Age, Dedication, Dedication::*};
use crate::state::{MomentKey::*, Report};

fn points(context: &crate::SimRuntime, actor: PlayerId) -> Vec<(u32, Option<Dedication>)> {
    context
        .reports()
        .progress
        .as_slice()
        .iter()
        .filter_map(|entry| match *entry {
            Report::EraScoreAwarded {
                player,
                points,
                dedication,
                ..
            } if player == actor => Some((points, dedication)),
            _ => None,
        })
        .collect()
}

#[test]
fn conquest_uses_retained_size_and_preserves_religious_pressure() {
    let (sim, city) = declare();
    for (old, retained, size) in [
        (13, 9, None),
        (14, 10, Some(10)),
        (20, 15, Some(15)),
        (34, 25, Some(25)),
    ] {
        let mut s = sim.snapshot();
        s.world_mut(&mut crate::SimRuntime::setup())
            .edit_city(city, |c| c.population = old);
        let pressure = s.cities().get(city).unwrap().faiths.clone();
        let mut sim = resume(&s, CHINA, 1);
        assault(&mut sim, CHINA, city, 1);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.population, retained);
        assert_eq!(c.faiths, pressure);
        for k in [10, 15, 20, 25] {
            assert_eq!(
                sim.state().history().contains(&(CHINA, CitySize(k))),
                size == Some(k)
            );
        }
        keep(&mut sim, CHINA, city);
    }
}

#[test]
fn academy_copy_counts_for_steam_before_size_but_only_original_builds_finish_encampments() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = outpost(&mut w);
    let c = w.state().cities().get(city).unwrap();
    let plot = c
        .territory
        .iter()
        .copied()
        .find(|&p| p != c.plot && w.state().board().is_passable_land(p))
        .unwrap();
    let academy = r
        .buildings
        .iter()
        .find(|b| b.district == i.encampment && b.completes_district)
        .unwrap()
        .kind;
    economy::complete_item(
        r,
        &mut w,
        city,
        ProductionItem::District {
            kind: i.encampment,
            plot,
        },
    );
    economy::complete_item(r, &mut w, city, ProductionItem::Building(academy));
    w.edit_city(city, |c| c.population = 20);
    w.pillage_building(city, academy);
    w.edit_age(CHINA, |a| {
        a.dedications.insert(HeartbeatOfSteam as usize);
    });
    w.set_world_era(Era::Industrial);
    let mut copy: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    for state in [&mut s, &mut copy] {
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        transfer(r, &mut w, city, CHINA, 100);
        assert!(
            w.state()
                .history()
                .contains(&(ROME, FullDistrict(i.encampment)))
        );
        assert!(
            !w.state()
                .history()
                .contains(&(CHINA, FullDistrict(i.encampment)))
        );
        assert!(w.state().history().contains(&(CHINA, CitySize(20))));
        assert!(!w.state().history().contains(&(CHINA, CitySize(15))));
        assert_eq!(
            points(&context, CHINA),
            [(1, Some(HeartbeatOfSteam)), (2, None)]
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        transfer(r, &mut w, city, ROME, 100);
        transfer(r, &mut w, city, CHINA, 100);
        assert_eq!(points(&context, ROME), [(2, None), (1, None)]);
        assert_eq!(points(&context, CHINA), [(1, Some(HeartbeatOfSteam))]);
    }
    assert_eq!(s, copy);
}

#[test]
fn replacement_palace_satisfies_both_early_quests_and_can_tip_a_dark_age_into_heroic() {
    let (r, i) = stock_rules();
    for d in [FreeInquiry, PenBrushAndVoice] {
        let mut s = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let second = outpost(&mut w);
        w.edit_age(ROME, |a| a.era_score = 0);
        ages::advance(&mut w, Era::Classical);
        let p = w.state().players().get(ROME).unwrap();
        assert_eq!(p.ages.age, Age::Dark);
        let threshold = ages::thresholds(p).1;
        w.edit_age(ROME, |a| {
            a.dedications.insert(d as usize);
            a.dedication_choices = 0;
            a.era_score = threshold - 1;
        });
        let first = capital(w.state(), ROME);
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        transfer(r, &mut w, first, CHINA, 100);
        assert!(
            w.state()
                .cities()
                .get(second)
                .unwrap()
                .has_building(i.palace)
        );
        assert_eq!(points(&context, ROME), [(1, Some(d))]);
        let mut w = s.world_mut(&mut context);
        ages::advance(&mut w, Era::Medieval);
        let p = w.state().players().get(ROME).unwrap();
        assert_eq!((p.ages.age, p.ages.dedication_choices), (Age::Heroic, 3));
        assert_eq!(ages::thresholds(p), (threshold + 14, threshold + 28));
        assert_eq!(
            w.state()
                .players()
                .get(CHINA)
                .unwrap()
                .ages
                .dedication_choices,
            1
        );
    }
}

#[test]
fn heroic_exploration_uses_home_continent_after_the_capital_falls() {
    let (r, _) = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let first = capital(w.state(), ROME);
    let second = outpost(&mut w);
    let home = w
        .state()
        .players()
        .get(ROME)
        .unwrap()
        .home_continent
        .unwrap();
    let overseas = if home == 1 { 2 } else { 1 };
    let replacement = w.state().cities().get(second).unwrap().plot;
    w.set_continent(replacement, overseas);
    w.edit_age(ROME, |a| {
        a.age = Age::Dark;
        a.era_score = 25;
    });
    ages::advance(&mut w, Era::Renaissance);
    let mut sim = resume(&s, ROME, 1);
    for d in [ReformTheCoinage, HicSuntDracones, Monumentality] {
        let order = Command::Progression(ProgressionOrder::ChooseDedication { dedication: d });
        let mut replay = resume(sim.state(), ROME, 1);
        assert_eq!(
            sim.execute(ROME, order.clone()).unwrap(),
            replay.execute(ROME, order).unwrap()
        );
        assert_eq!(sim.state(), replay.state());
        assert!(
            sim.validate(
                ROME,
                &Command::Progression(ProgressionOrder::ChooseDedication { dedication: d })
            )
            .is_err()
        );
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    transfer(r, &mut w, first, CHINA, 100);
    assert_eq!(capital(w.state(), ROME), second);
    assert_eq!(
        lifecycle::placement_population(r, w.state(), ROME, replacement).0,
        4
    );
    let ctx = crate::modifiers::EvalContext::for_city(ROME, second);
    let loyalty = |s: &GameState| {
        crate::modifiers::sum_i32(
            r,
            s,
            c6_rules::TargetKind::City,
            c6_rules::Channel::LoyaltyPerTurn,
            &ctx,
        )
    };
    let active = loyalty(w.state());
    ages::advance(&mut w, Era::Industrial);
    assert_eq!(active - loyalty(w.state()), 2);
    assert_eq!(
        lifecycle::placement_population(r, w.state(), ROME, replacement).0,
        1
    );
}

#[test]
fn reconquest_can_convert_the_attackers_own_holy_city_and_credit_the_defending_founder() {
    use c6_core::{BeliefId, ReligionId};
    use crate::state::{CityFaith, Religion};
    let (_, i) = stock_rules();
    let (sim, city) = declare();
    for initiated in [false, true] {
        let mut s = sim.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let roman = w.insert_religion(Religion {
            id: ReligionId::NONE,
            founder: ROME,
            holy_city: capital(w.state(), ROME),
            founder_belief: i.belief_tithe,
            follower_belief: i.belief_work_ethic,
            worship: None,
            enhancer: None,
        });
        let chinese = w.register_religion(Religion {
            id: ReligionId::NONE,
            founder: CHINA,
            holy_city: city,
            founder_belief: BeliefId::NONE,
            follower_belief: i.belief_choral_music,
            worship: None,
            enhancer: None,
        });
        // The occupied holy city's 4/4/6 followers become 2/3/5 after
        // the siege. Rome's pressure stays constant across reconstruction.
        w.edit_city(city, |c| {
            c.population = 14;
            c.original_owner = CHINA;
        });
        w.edit_city(city, |c| {
            c.faiths = [
                (ReligionId::NONE, 26, false),
                (chinese, 27, true),
                (roman, 47, initiated),
            ]
            .into_iter()
            .map(|(religion, pressure, initiated)| CityFaith {
                religion,
                pressure_q8: pressure * 256,
                initiated,
            })
            .collect();
        });
        w.edit_age(ROME, |a| {
            a.dedications.insert(ExodusOfTheEvangelists as usize);
        });
        let mut sim = resume(&s, CHINA, 1);
        let before = sim.state().players().get(ROME).unwrap().ages.era_score;
        assert_eq!(
            sim.state().cities().get(city).unwrap().majority_religion(),
            None
        );
        assault(&mut sim, CHINA, city, 1);
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(
            (c.owner, c.followers(roman), c.majority_religion()),
            (CHINA, 5, Some(roman))
        );
        assert!(c.initiated(roman));
        assert!(s.history().contains(&(ROME, WartimeConversion(c.plot))));
        assert!(s.history().contains(&(ROME, HolyCityConversion(chinese))));
        assert_eq!(
            s.players().get(ROME).unwrap().ages.era_score - before,
            if initiated { 7 } else { 9 }
        );
    }
}
