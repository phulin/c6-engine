use super::*;
use c6_core::BeliefId;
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
            w.set_city_population(home, pop);
            w.clear_city_faiths(home);
            for id in [none, a, b] {
                w.add_city_religion_pressure(home, id, 100);
            }
            let city = w.state().cities().get(home).unwrap();
            assert_eq!([none, a, b].map(|id| city.followers(id)), expected);
            assert_eq!(city.majority_religion(), majority);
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
        w.set_city_population(home, 3);
        assert_eq!(
            w.state()
                .cities()
                .get(home)
                .unwrap()
                .pressure_q8(ReligionId::NONE),
            150 * 256
        );
        w.add_city_religion_pressure(home, rival, 500);
        w.found_city_religion(home, faith);
        let city = w.state().cities().get(home).unwrap();
        assert_eq!(city.pressure_q8(rival), 0);
        assert_eq!(city.pressure_q8(faith), 600 * 256);
        w.set_city_population(home, 4);
        w.set_city_population(home, 2);
        let city = w.state().cities().get(home).unwrap();
        assert_eq!(city.pressure_q8(faith), 650 * 256);
        assert!(city.initiated(faith));
        w.add_city_religion_pressure(home, rival, 101);
        w.remove_city_religion_pressure(home, faith, 75);
        assert_eq!(
            w.state().cities().get(home).unwrap().pressure_q8(rival),
            101 * 64
        );
        w.remove_city_religion_pressure(home, rival, 100);
        let city = w.state().cities().get(home).unwrap();
        assert_eq!(city.pressure_q8(ReligionId::NONE), 150 * 256);
        assert!(!city.initiated(faith));
        w.add_city_religion_pressure(home, faith, 300);
        assert_eq!(w.initiate_city_majority(home), Some(faith));
        assert_eq!(w.initiate_city_majority(home), None);
    });
}

#[test]
fn prophet_checks_its_tile_but_founding_converts_all_completed_sites() {
    let r = stock_rules();
    let (mut sim, (holy, other, unfinished, foreign, prophet)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            let holy = found(w, A, 2);
            let other = found(w, A, 7);
            let unfinished = found(w, A, 12);
            let foreign = found(w, B, 18);
            for (city, x) in [(other, 8), (unfinished, 13), (foreign, 19)] {
                economy::complete_item(
                    w,
                    city,
                    ProductionItem::District {
                        kind: c6_core::DistrictKind::HolySite,
                        plot: plot(x),
                    },
                );
                let d = w.state().board().district(plot(x)).unwrap();
                w.set_district_pillaged(d, city == other);
                w.set_district_completed(d, city != unfinished);
            }
            {
                w.set_dedication(A, c6_rules::Dedication::ExodusOfTheEvangelists);
            };
            w.complete_wonder(c6_core::WonderKind::Stonehenge, holy, plot(3));
            let prophet = spawn(w, A, c6_core::UnitKind::GreatProphet, 3);
            let valid = |w: &WorldMut<'_>| {
                religion::can_found_religion(
                    r,
                    w.state(),
                    A,
                    prophet,
                    BeliefId::Tithe,
                    BeliefId::WorkEthic,
                )
            };
            assert!(valid(w).is_err());
            w.set_pantheon(A, Some(BeliefId::GodOfCraftsmen));
            for x in [2, 8, 13, 19] {
                w.move_unit(prophet, plot(x));
                assert!(valid(w).is_err(), "x={x}");
            }
            w.move_unit(prophet, plot(3));
            w.set_unit_movement(prophet, MovementPoints::ZERO);
            assert!(valid(w).is_err());
            w.set_unit_movement(prophet, w.unit(prophet).movement_start);
            assert_eq!(valid(w), Ok(holy));
            (holy, other, unfinished, foreign, prophet)
        });
    sim.execute(
        A,
        Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief: BeliefId::Tithe,
            follower_belief: BeliefId::WorkEthic,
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
