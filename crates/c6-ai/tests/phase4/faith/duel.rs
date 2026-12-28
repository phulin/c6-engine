use super::*;
use c6_core::ReligionId;
use c6_rules::{BeliefKind, GreatPersonClass::Prophet, Leader};
use c6_sim::{
    MatchConfig,
    progression::{
        great_people::{Currency, Order},
        religion,
    },
};
use c6_state::{VictoryKind, climate::MapSize};

fn resume(sim: &Simulator, edit: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut s: GameState = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    edit(&mut s.world_mut(&mut DeltaLog::new()));
    Simulator::from_snapshot(s).with_runtime_verification(true)
}

fn pantheon(belief: BeliefId) -> Command {
    Command::Religion(ReligionOrder::FoundPantheon { belief })
}

fn choices(sim: &Simulator, actor: PlayerId) -> Vec<BeliefId> {
    PlayerView::from_simulator(sim, actor)
        .unwrap()
        .available_pantheons()
}

#[test]
fn stock_duel_rotates_before_income_and_waits_for_the_first_capital() {
    let base = Simulator::new_stock_with_leaders(
        MatchConfig::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let ids = stock_rules().1;
    assert_eq!(base.state().pantheon_founder(), Some(A));
    let mut sim = resume(&base, |w| {
        w.player_mut(A).unwrap().set_faith(8000);
        w.player_mut(B).unwrap().set_faith(2501);
    });
    assert_eq!(choices(&sim, A).len(), 23);
    assert!(choices(&sim, B).is_empty());
    // Even with more Faith, Rome cannot keep its reservation next round.
    for _ in 0..sim.state().players().len() {
        sim.execute(sim.state().active_player(), Command::EndTurn)
            .unwrap();
        if sim.state().active_player() == A {
            break;
        }
    }
    assert_eq!(sim.state().pantheon_founder(), Some(B));
    let rites = ids.belief_fertility_rites;
    assert!(sim.validate(A, &pantheon(rites)).is_err());
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(B, pantheon(rites)).unwrap();
    let p = sim.state().players().get(B).unwrap();
    assert_eq!(p.faith, 1);
    assert_eq!(p.unit_built_count(ids.builder), 0);
    let settler = *p
        .units
        .iter()
        .find(|&&id| sim.state().units().get(id).unwrap().kind == ids.settler)
        .unwrap();
    let mut sim = resume(&sim, |_| {});
    sim.execute(
        B,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Capital".into(),
        }),
    )
    .unwrap();
    let p = sim.state().players().get(B).unwrap();
    assert_eq!(p.unit_built_count(ids.builder), 1);
    assert_eq!(
        p.units
            .iter()
            .filter(|&&u| sim.state().units().get(u).unwrap().kind == ids.builder)
            .count(),
        1
    );
    assert!(choices(&sim, B).is_empty());
    assert!(
        sim.validate(B, &pantheon(ids.belief_religious_settlements))
            .is_err()
    );
}

#[test]
fn prophet_patronage_spends_live_faith_without_passing_the_reservation() {
    let ids = stock_rules().1;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.edit_climate(|c| c.map_size = Some(MapSize::Duel));
        w.player_mut(A).unwrap().set_faith(77499);
        w.player_mut(B).unwrap().set_faith(77498);
    });
    let offer = sim.state().great_people().offer(Prophet).unwrap();
    assert_eq!(offer.cost, 60);
    sim.execute(
        A,
        Command::GreatPerson(Order::Patronize(offer.person, Currency::Faith)),
    )
    .unwrap();
    let mut sim = resume(&sim, |_| {});
    assert_eq!(sim.state().players().get(A).unwrap().faith, 2499);
    assert_eq!(sim.state().pantheon_founder(), Some(A));
    for actor in [A, B] {
        assert!(choices(&sim, actor).is_empty());
    }
    let settlements = ids.belief_religious_settlements;
    assert!(sim.validate(A, &pantheon(settlements)).is_err());
    let dead = resume(&sim, |w| {
        let mut p = w.player_mut(A).unwrap();
        p.set_faith(2500);
        p.set_alive(false);
    });
    assert!(choices(&dead, A).is_empty());
    assert!(choices(&dead, B).is_empty());
    sim = resume(&sim, |w| w.player_mut(A).unwrap().set_faith(2500));
    sim.execute(A, pantheon(settlements)).unwrap();
    assert_eq!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .unit_built_count(ids.settler),
        1
    );
    let next = sim.state().great_people().offer(Prophet).unwrap().person;
    let second = Command::GreatPerson(Order::Patronize(next, Currency::Faith));
    let mut sim = resume(&sim, |w| w.player_mut(A).unwrap().set_faith(100000));
    assert!(sim.validate(A, &second).is_err());
    sim = resume(&sim, |w| w.set_active_player(B));
    sim.execute(B, second).unwrap();
    assert!(sim.state().great_people().offer(Prophet).is_none());
    for actor in [A, B] {
        assert!(sim.state().great_people().received(actor, Prophet));
    }
}

#[test]
fn exhausted_xp2_pantheons_offer_no_action_or_grant() {
    let (rules, ids) = stock_rules();
    for key in [
        "oral_tradition",
        "goddess_of_the_harvest",
        "church_property",
        "burial_grounds",
    ] {
        assert!(!rules.beliefs.iter().any(|b| b.key == key));
    }
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.player_mut(A).unwrap().set_faith(2500);
        for b in rules
            .beliefs
            .iter()
            .filter(|b| b.kind == BeliefKind::Pantheon)
        {
            w.claim_pantheon(B, b.id);
        }
    });
    assert_eq!(sim.state().pantheon_founder(), Some(A));
    assert!(choices(&sim, A).is_empty());
    let before = sim.snapshot();
    assert!(
        sim.execute(A, pantheon(ids.belief_fertility_rites))
            .is_err()
    );
    assert_eq!(sim.state(), &before);
}

#[test]
fn founding_with_an_enhancer_scores_two_beliefs_and_scripture_spreads_in_order() {
    let ids = stock_rules().1;
    let (mut sim, (prophet, apostle, near, far)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let near = found(w, B, 10);
        let far = found(w, B, 18);
        w.complete_wonder(ids.stonehenge, home, plot(3));
        w.player_mut(A).unwrap().set_faith(2500);
        (
            spawn(w, A, ids.great_prophet, 3),
            spawn(w, A, ids.apostle, 2),
            near,
            far,
        )
    });
    let founding = Command::Religion(ReligionOrder::FoundReligion {
        prophet,
        founder_belief: belief("scripture"),
        follower_belief: ids.belief_work_ethic,
    });
    assert!(sim.validate(A, &founding).is_err());
    sim.execute(A, pantheon(ids.belief_god_of_craftsmen))
        .unwrap();
    let score = |s: &Simulator| {
        lifecycle::victory_score(s.rules(), s.state(), A)
            - s.state().players().get(A).unwrap().ages.era_score as i32
    };
    let start = score(&sim);
    sim.execute(A, founding).unwrap();
    assert_eq!(score(&sim), start + 10);
    let faith = sim.state().players().get(A).unwrap().religion.unwrap();
    sim = resume(&sim, |w| w.edit_unit(apostle, |u| u.religion = Some(faith)));
    sim.execute(
        A,
        Command::Religion(ReligionOrder::EvangelizeBelief {
            apostle,
            belief: ids.belief_tithe,
        }),
    )
    .unwrap();
    assert_eq!(score(&sim), start + 15);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    // Holy city contributes 4 * 125%. The newly converted foreign city
    // contributes 1 to the next city during this same founder turn.
    for (city, pressure) in [(near, 45), (far, 48)] {
        w.edit_city(city, |c| c.add_religion_pressure(faith, pressure));
    }
    religion::settle_passive_pressure(&mut w, A);
    assert_eq!(w.state().cities().get(near).unwrap().followers(faith), 1);
    assert_eq!(
        w.state().cities().get(far).unwrap().pressure_q8(faith),
        49 * 256
    );
    assert!(w.state().pending_victory().is_none());
    religion::settle_passive_pressure(&mut w, A);
    assert_eq!(w.state().pending_victory().unwrap().winner, A);
}

#[test]
fn conquest_refreshes_the_religious_vote_only_when_followers_change() {
    let ids = stock_rules().1;
    for (population, capital) in [(1, false), (4, false), (1, true), (4, true)] {
        let (mut sim, (target, unit, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
            let converted = found(w, A, 2);
            found(w, A, 19);
            let (target, holy) = if capital {
                (found(w, B, 8), found(w, B, 14))
            } else {
                let holy = found(w, B, 14);
                (found(w, B, 8), holy)
            };
            let prophet = spawn(w, B, ids.great_prophet, 14);
            let faith = religion::apply_found_religion(
                w,
                B,
                prophet,
                holy,
                ids.belief_tithe,
                ids.belief_work_ethic,
            );
            w.edit_city(converted, |c| c.found_religion(faith));
            w.edit_city(target, |c| {
                c.population = population;
                c.hp = 1;
            });
            w.edit_city(target, |c| c.found_religion(faith));
            w.set_war(A, B, true);
            (target, spawn(w, A, ids.warrior, 7), faith)
        });
        assert!(religion::evaluate_religious_victory(sim.state()).is_none());
        let before = sim.state().cities().get(target).unwrap().faiths.clone();
        attack(&mut sim, unit, 8);
        let c = sim.state().cities().get(target).unwrap();
        assert_eq!(c.owner, A);
        assert_eq!(c.faiths, before);
        assert_eq!(c.majority_religion(), Some(faith));
        assert_eq!(c.followers(faith), if population == 1 { 1 } else { 2 });
        assert_eq!(
            c.followers(ReligionId::NONE),
            if population == 1 { 0 } else { 1 }
        );
        // City creation precedes the population change on transfer.
        let expected = if capital {
            Some((A, VictoryKind::Domination))
        } else {
            (population == 4).then_some((B, VictoryKind::Religion))
        };
        assert_eq!(
            sim.state().pending_victory().map(|v| (v.winner, v.kind)),
            expected
        );
        let mut sim = resume(&sim, |_| {});
        sim.execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city: target,
                disposition: Choice::Keep,
            }),
        )
        .unwrap();
        assert_eq!(sim.state().victory().map(|v| (v.winner, v.kind)), expected);
    }
}

#[test]
fn city_patron_goddess_counts_completed_specialty_districts_even_if_pillaged() {
    use c6_rules::{Channel, TargetKind};
    use c6_sim::modifiers::{self, EvalContext};
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 17);
        w.player_mut(A)
            .unwrap()
            .set_pantheon(Some(belief("city_patron_goddess")));
        let ctx = EvalContext::for_city(A, city);
        let bonus = |w: &WorldMut<'_>| {
            modifiers::sum_i32(
                r,
                w.state(),
                TargetKind::City,
                Channel::DistrictProductionPercent,
                &ctx,
            )
        };
        assert_eq!(bonus(w), 25);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            ProductionItem::District {
                kind: i.holy_site,
                plot: plot(4),
            },
        );
        assert_eq!(bonus(w), 0);
        let district = w.state().board().district(plot(4)).unwrap();
        w.edit_district(district, |d| d.pillaged = true);
        assert_eq!(bonus(w), 0);
        w.edit_district(district, |d| d.pillaged = false);
        assert_eq!(bonus(w), 0);
    });
}
