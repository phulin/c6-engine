use super::*;
use c6_core::ReligionId;
use c6_rules::{Age, Dedication, Era};
use c6_sim::ReligionOrder;
use c6_sim::progression::religion;
use c6_sim::state::Religion;

fn establish(w: &mut WorldMut<'_>, owner: PlayerId, city: CityId) -> ReligionId {
    let ids = stock_rules().1;
    w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder: owner,
        holy_city: city,
        founder_belief: if owner == A {
            ids.belief_tithe
        } else {
            belief("pilgrimage")
        },
        follower_belief: if owner == A {
            ids.belief_work_ethic
        } else {
            ids.belief_choral_music
        },
        worship: None,
        enhancer: None,
    })
}
fn dedicate(w: &mut WorldMut<'_>, pid: PlayerId, age: Age) {
    w.edit_age(pid, |a| {
        a.age = age;
        a.dedications
            .insert(Dedication::ExodusOfTheEvangelists as usize);
    });
}

fn score(w: &WorldMut<'_>, player: PlayerId) -> u32 {
    w.state().players().get(player).unwrap().ages.era_score
}

#[test]
fn first_living_pantheon_uses_start_era_and_complete_beliefs_use_world_order() {
    let ids = stock_rules().1;
    let (mut sim, apostle) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, B, 17);
        w.set_world_era(Era::Medieval);
        religion::apply_found_pantheon(w, A, ids.belief_god_of_craftsmen);
        religion::apply_found_pantheon(w, B, ids.belief_fertility_rites);
        assert_eq!([score(w, A), score(w, B)], [2, 1]);
        let first = establish(w, A, a);
        let other = establish(w, B, b);
        w.edit_religion(first, |r| {
            r.enhancer = Some(belief("scripture"));
            r.worship = Some(belief("mosque"));
        });
        w.edit_religion(other, |r| r.enhancer = Some(belief("holy_order")));
        w.set_active_player(B);
        let u = spawn(w, B, ids.apostle, 17);
        w.edit_unit(u, |u| u.religion = Some(other));
        u
    });
    sim.execute(
        B,
        Command::Religion(ReligionOrder::EvangelizeBelief {
            apostle,
            belief: belief("cathedral"),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(B).unwrap().ages.era_score, 4);
}

#[test]
fn holy_city_war_and_initiation_awards_have_distinct_lifetimes() {
    let ids = stock_rules().1;
    let (sim, (target, faith, rival)) = scenario(&[PlayerKind::Major; 3], |w| {
        let home = found(w, A, 2);
        let target = found(w, B, 12);
        found(w, C, 21);
        let faith = establish(w, A, home);
        let rival = establish(w, B, target);
        dedicate(w, A, Age::Normal);
        dedicate(w, C, Age::Dark);
        // A foreign missionary spreads A's religion. The holy city changes
        // religion at peace, then returns to its original faith.
        w.edit_city(target, |c| c.add_religion_pressure(faith, 190));
        let unit = spawn(w, C, ids.missionary, 11);
        w.edit_unit(unit, |u| u.religion = Some(faith));
        religion::apply_spread_religion(w, unit, target, faith);
        assert_eq!([score(w, A), score(w, C)], [6, 0]);
        w.edit_city(target, |c| c.add_religion_pressure(rival, 400));
        (target, faith, rival)
    });
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_war(A, B, true);
    for (evict, expected) in [(false, 9), (false, 9), (true, 11)] {
        w.edit_city(target, |c| {
            if evict {
                c.remove_other_religions(rival, 100);
            }
            c.add_religion_pressure(rival, 500);
            let n = c.pressure_q8(rival) - c.pressure_q8(faith) - 256;
            c.add_pressure_q8(faith, n);
            assert_eq!(c.majority_religion(), Some(rival));
        });
        religion::settle_passive_pressure(&mut w, A);
        assert_eq!(
            w.state().cities().get(target).unwrap().majority_religion(),
            Some(faith)
        );
        assert_eq!(score(&w, A), expected);
    }
}

#[test]
fn population_loss_can_initiate_a_faith_and_free_cities_give_no_war_moment() {
    for age in [Age::Normal, Age::Dark, Age::Golden, Age::Heroic] {
        scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::FreeCities],
            |w| {
                let home = found(w, A, 2);
                let other = found(w, B, 16);
                let target = found(w, C, 9);
                let first = establish(w, A, home);
                let second = establish(w, B, other);
                dedicate(w, A, age);
                w.edit_city(target, |c| c.population = 5);
                w.edit_city(target, |c| {
                    c.add_religion_pressure(second, 250);
                    c.add_religion_pressure(first, 250);
                    assert_eq!(c.majority_religion(), None);
                });
                assert!(economy::credit_food(w, target, -1));
                assert_eq!(score(w, A), if age.is_golden() { 0 } else { 2 });
                assert!(w.state().cities().get(target).unwrap().initiated(first));
            },
        );
    }
}
