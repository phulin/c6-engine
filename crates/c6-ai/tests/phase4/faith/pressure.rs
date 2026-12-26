use super::*;
use c6_core::ReligionId;
use c6_sim::ReligionOrder;
use c6_sim::progression::religion;

#[test]
fn tied_remainders_go_to_later_entries_and_half_is_a_majority() {
    let [a, b] = [ReligionId::new(0), ReligionId::new(1)];
    let none = ReligionId::NONE;
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 18);
        for (pop, expected, majority) in [(4, [1, 1, 2], Some(b)), (5, [1, 2, 2], None)] {
            w.edit_city(home, |c| c.population = pop);
            w.edit_city(home, |c| {
                c.faiths.clear();
                for id in [none, a, b] {
                    c.add_religion_pressure(id, 100);
                }
                assert_eq!([none, a, b].map(|id| c.followers(id)), expected);
                assert_eq!(c.majority_religion(), majority);
            });
        }
    });
}

#[test]
fn growth_uses_previous_majority_and_shrinkage_keeps_pressure() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 19);
        let faith = ReligionId::new(0);
        let rival = ReligionId::new(1);
        w.edit_city(home, |c| c.population = 3);
        w.edit_city(home, |c| {
            assert_eq!(c.pressure_q8(ReligionId::NONE), 150 * 256);
            c.add_religion_pressure(rival, 500);
            c.found_religion(faith);
            assert_eq!(c.pressure_q8(rival), 0);
            assert_eq!(c.pressure_q8(faith), 600 * 256);
        });
        w.edit_city(home, |c| c.population = 4);
        w.edit_city(home, |c| c.population = 2);
        w.edit_city(home, |c| {
            assert_eq!(c.pressure_q8(faith), 650 * 256);
            assert!(c.initiated(faith));
            c.add_religion_pressure(rival, 101);
            c.remove_other_religions(faith, 75);
            assert_eq!(c.pressure_q8(rival), 101 * 64);
            c.remove_other_religions(rival, 100);
            assert_eq!(c.pressure_q8(ReligionId::NONE), 150 * 256);
            assert!(!c.initiated(faith));
            c.add_religion_pressure(faith, 300);
            assert_eq!(c.initiate_majority(), Some(faith));
            assert_eq!(c.initiate_majority(), None);
        });
    });
}

#[test]
fn prophet_checks_its_tile_but_founding_converts_all_completed_sites() {
    let (r, ids) = stock_rules();
    let (mut sim, (holy, other, unfinished, foreign, prophet)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            let holy = found(w, A, 2);
            let other = found(w, A, 7);
            let unfinished = found(w, A, 12);
            let foreign = found(w, B, 18);
            for (city, x) in [(other, 8), (unfinished, 13), (foreign, 19)] {
                let rt = SimRuntime::rebuild(w.state());
                economy::complete_item(
                    r,
                    w,
                    &rt,
                    city,
                    ProductionItem::District {
                        kind: ids.holy_site,
                        plot: plot(x),
                    },
                );
                let d = w.state().board().district(plot(x)).unwrap();
                w.edit_district(d, |d| {
                    d.pillaged = city == other;
                    d.completed = city != unfinished;
                });
            }
            w.edit_age(A, |a| {
                a.dedications
                    .insert(c6_rules::Dedication::ExodusOfTheEvangelists as usize);
            });
            w.complete_wonder(ids.stonehenge, holy, plot(3));
            let prophet = spawn(w, A, ids.great_prophet, 3);
            let valid = |w: &WorldMut<'_>| {
                religion::can_found_religion(
                    r,
                    w.state(),
                    A,
                    prophet,
                    ids.belief_tithe,
                    ids.belief_work_ethic,
                )
            };
            assert!(valid(w).is_err());
            w.player_mut(A)
                .unwrap()
                .set_pantheon(Some(ids.belief_god_of_craftsmen));
            for x in [2, 8, 13, 19] {
                w.move_unit(prophet, plot(x));
                assert!(valid(w).is_err(), "x={x}");
            }
            w.move_unit(prophet, plot(3));
            w.edit_unit(prophet, |u| u.movement = MovementPoints::ZERO);
            assert!(valid(w).is_err());
            w.edit_unit(prophet, |u| u.movement = u.movement_start);
            assert_eq!(valid(w), Ok(holy));
            (holy, other, unfinished, foreign, prophet)
        });
    sim.execute(
        A,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief: ids.belief_tithe,
            follower_belief: ids.belief_work_ethic,
        }),
    )
    .unwrap();
    let faith = sim.state().players().get(A).unwrap().religion.unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 7);
    let majority = |id| sim.state().cities().get(id).unwrap().majority_religion();
    assert_eq!(
        [holy, other, unfinished, foreign].map(majority),
        [Some(faith), Some(faith), None, None]
    );
}
