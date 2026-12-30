use super::*;
use c6_core::{BuildingKind, ImprovementKind, TechKind, UnitKind};
use c6_rules::{Age, Dedication, Era, Feature, WorkKind};
use c6_sim::progression::{culture::settle_tourism, parks};
use c6_sim::state::works::{Park, Venue, Work};

fn building(key: &str) -> c6_core::BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn civic(key: &str) -> c6_core::CivicKind {
    stock_rules()
        .civics
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn income(w: &WorldMut<'_>) -> i32 {
    player_tourism_per_turn(stock_rules(), w.state(), A)
}

#[test]
fn studio_uses_destination_era_after_religious_reduction_and_city_rounding() {
    scenario(&[PlayerKind::Major; 3], |w| {
        let city = found(w, A, 3);
        let remote = found(w, A, 9);
        found(w, B, 14);
        found(w, C, 20);
        for (rival, era) in [(B, Era::Modern), (C, Era::Industrial)] {
            w.set_met(A, rival);
            let p = w.player_facts_mut(rival).unwrap();
            p.era = era;
            p.civics.insert(civic("the_enlightenment").index());
        }
        let studio = building("film_studio");
        let mall = building("shopping_mall");
        w.add_city_building(city, studio);
        w.add_city_building(city, BuildingKind::Amphitheater);
        w.add_city_building(remote, mall);
        for (kind, venue) in [
            (WorkKind::Writing, BuildingKind::Amphitheater),
            (WorkKind::Relic, BuildingKind::Palace),
        ] {
            w.edit_works(city, |v| {
                v.push(Work {
                    authorship: None,
                    artifact: None,
                    relic: (kind == WorkKind::Relic).then_some(0),
                    kind,
                    creator: UnitId::NONE,
                    slot: Slot {
                        city,
                        venue: Venue::Building(venue),
                        index: 0,
                    },
                    movable_on: 0,
                })
            });
        }
        assert_eq!(income(w), 14);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Printing.index());
        assert_eq!(income(w), 16);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Computers.index());
        assert_eq!(income(w), 20);
        w.player_facts_mut(A)
            .unwrap()
            .civics
            .insert(civic("environmentalism").index());
        assert_eq!(income(w), 24);
        w.pillage_building(city, BuildingKind::Amphitheater);
        assert_eq!(income(w), 24, "displayed works survive pillage");
        let flows = |w: &WorldMut<'_>| {
            [B, C].map(|id| w.state().players().get(A).unwrap().cumulative_tourism[id.index()])
        };
        settle_tourism(w, A);
        // 6 writing and 6 religious reach each rival. Only B doubles those,
        // and the other city's 6 from its mall remain independent.
        assert_eq!(flows(w), [30, 18]);
        w.pillage_building(city, studio);
        w.pillage_building(remote, mall);
        settle_tourism(w, A);
        assert_eq!(flows(w), [42, 30]);
    });
}

#[test]
fn conservation_and_golden_age_requirements_recheck_operating_buildings() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let wall = building("tsikhe");
        w.add_city_building(city, wall);
        w.add_city_building(city, building("arena"));
        let faith = |w: &WorldMut<'_>| economy::city_yields(r, w.state(), city).faith;
        // Four Faith plus 10% gives 1,126 ticks before display rounding.
        assert_eq!(faith(w), 439);
        assert_eq!(income(w), 0);
        w.edit_age(A, |a| a.age = Age::Golden);
        assert_eq!(income(w), 0);
        // The two grants combine before the multiplier and round only once.
        assert_eq!(faith(w), 879);
        w.player_facts_mut(A)
            .unwrap()
            .civics
            .insert(civic("conservation").index());
        for (age, n) in [(Age::Golden, 7), (Age::Heroic, 7), (Age::Normal, 4)] {
            w.edit_age(A, |a| a.age = age);
            assert_eq!(income(w), n);
        }
        w.pillage_building(city, wall);
        assert_eq!(income(w), 1);
    });
}

#[test]
fn marae_counts_unworked_and_impassable_features_but_only_yields_on_passable_features() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 4);
        let p = plot(5);
        w.set_feature(p, Feature::Woods);
        w.set_feature(plot(3), Feature::Ice);
        w.claim_plot_for_city(city, plot(6));
        w.set_feature(plot(6), Feature::Lake);
        w.claim_plot_for_city(city, plot(8));
        w.set_feature(plot(8), Feature::Woods);
        let output = |w: &WorldMut<'_>, p| economy::plot_yields(r, w.state(), p, Some(A));
        let before = output(w, p);
        let ice = output(w, plot(3));
        let venue = building("marae");
        w.add_city_building(city, venue);
        assert_eq!(
            output(w, p) - before,
            c6_core::Yields::whole(0, 0, 0, 0, 1, 1)
        );
        assert_eq!(output(w, plot(3)), ice);
        assert_eq!(income(w), 0);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Flight.index());
        assert_eq!(income(w), 2);
        w.set_improvement(p, ImprovementKind::Plantation);
        assert_eq!(
            income(w),
            3,
            "Flight also counts developed culture on the plantation"
        );
        w.pillage_building(city, venue);
        assert_eq!(income(w), 0);
    });
}

#[test]
fn signed_resort_output_cannot_reduce_a_different_citys_foreign_visitors() {
    let r = stock_rules();
    let resort = r
        .improvements
        .iter()
        .find(|d| d.seaside_resort)
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        let remote = found(w, A, 9);
        found(w, B, 17);
        w.set_met(A, B);
        w.add_city_building(remote, building("shopping_mall"));
        w.set_feature(plot(3), Feature::Marsh);
        w.set_improvement(plot(4), resort);
        assert_eq!(parks::appeal(r, w.state(), plot(4)), -1);
        assert_eq!(income(w), 3);
        w.set_improvement_pillaged(plot(4), true);
        assert_eq!(income(w), 2);
        settle_tourism(w, A);
        assert_eq!(
            w.state().players().get(A).unwrap().cumulative_tourism[B.index()],
            4
        );
    });
}

#[test]
fn transferred_park_preserves_founder_dedication_and_sums_signed_appeal_before_scaling() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 12);
        let plots = parks::site(w.state(), plot(10)).unwrap();
        for p in plots {
            w.claim_plot_for_city(city, p);
            w.set_feature(p, Feature::Woods);
        }
        w.create_park(Park {
            founder: B,
            city,
            plots,
        });
        w.edit_age(B, |a| {
            a.age = Age::Golden;
            a.dedications.insert(Dedication::WishYouWereHere as usize);
        });
        w.transfer_city(city, A);
        assert_eq!(income(w), 20);
    });
    let mut s: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let plots = s.parks()[0].plots;
    assert_eq!(s.parks()[0].founder, B);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_feature(plots[1], Feature::Marsh);
    w.set_feature(plots[2], Feature::Marsh);
    // The two northern/southern end tiles now contribute -2 each.
    assert_eq!(income(&w), -2);
    w.set_feature(plots[1], Feature::Woods);
    assert_eq!(income(&w), 8);
    w.edit_age(B, |a| a.age = Age::Normal);
    assert_eq!(income(&w), 4);
}

#[test]
fn ski_resort_checks_adjacent_site_before_spending_and_lacks_tunnel_or_beach_bonuses() {
    let r = stock_rules();
    let ski = ImprovementKind::SkiResort;
    assert!(r.improvement(ski).disaster_resistant);
    for case in [
        "early", "engineer", "water", "distant", "foreign", "adjacent", "volcano", "valid",
    ] {
        let p = plot(4);
        let (mut sim, (city, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            let foreign = found(w, B, 19);
            let remote = found(w, A, 12);
            let cristo = r
                .wonders
                .iter()
                .find(|d| d.key == "cristo_redentor")
                .unwrap()
                .kind;
            w.complete_wonder(cristo, remote, plot(13));
            if case != "early" {
                w.player_facts_mut(A)
                    .unwrap()
                    .civics
                    .insert(civic("professional_sports").index());
            }
            if case == "foreign" {
                w.transfer_territory(foreign, p);
            }
            w.set_terrain(p, Terrain::Mountain, false);
            if case == "water" {
                w.set_terrain(plot(5), Terrain::Coast, false);
            }
            if case == "adjacent" {
                w.set_improvement(plot(3), ski);
            }
            if case == "volcano" {
                w.set_feature(p, Feature::Volcano);
            }
            let kind = if case == "engineer" {
                UnitKind::MilitaryEngineer
            } else {
                UnitKind::Builder
            };
            let builder = spawn(w, A, kind, if case == "distant" { 6 } else { 5 });
            (city, builder)
        });
        let valid = case == "valid";
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(!v.legal_improvements(builder).contains(&ski));
        assert_eq!(
            c6_sim::movement::infrastructure::can_build_adjacent(
                sim.rules(),
                sim.state(),
                A,
                builder,
                p,
                ski,
            ),
            valid,
            "{case}"
        );
        let order = Command::Unit(UnitOrder::ImproveAdjacent {
            builder,
            plot: p,
            improvement: ski,
        });
        let before = sim.snapshot();
        assert_eq!(sim.execute(A, order).is_ok(), valid, "{case}");
        if !valid {
            assert_eq!(&before, sim.state());
            continue;
        }
        let after = sim.state();
        assert_eq!(after.board().improvement(p), Some(ski));
        assert_eq!(after.board().route(p), c6_core::RouteTier::None);
        let u = after.units().get(builder).unwrap();
        assert!(u.movement.is_zero());
        assert_eq!(u.charges + 1, before.units().get(builder).unwrap().charges);
        let tourism = |s: &GameState| player_tourism_per_turn(r, s, A);
        assert_eq!(
            tourism(after) - tourism(&before),
            parks::appeal(r, after, p)
        );
        let amenities = |s: &GameState| economy::city_net_amenities(r, s, city);
        assert_eq!(amenities(after) - amenities(&before), 1);
    }
}
