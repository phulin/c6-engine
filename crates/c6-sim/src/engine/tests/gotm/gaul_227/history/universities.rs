//! Controlled assignments from the fifth founding. Supply the jobs,
//! amenities and completion order, plus all population changes except
//! the first size ten moment. The reports constrain but do not establish
//! the production orders, envoy counts or dedication.
use super::*;
use c6_core::{BuildingKind, DistrictKind};
mod credits;
mod petra;

pub(super) fn compare(pair: &Value, w: &mut WorldMut<'_>, cities: &[CityId]) {
    let r = stock_rules();
    let [capital, second, third, fourth, fifth]: [CityId; 5] = cities.try_into().unwrap();
    let records = &pair["cities"];
    let history = cities
        .iter()
        .enumerate()
        .map(|(n, _)| report(pair, &records[n]))
        .collect::<Vec<_>>();
    let project = ProductionItem::Project(
        r.projects
            .iter()
            .find(|d| d.key == "campus_research_grants")
            .unwrap()
            .kind,
    );
    let mine = |w: &mut WorldMut<'_>, city, site: u32| {
        assert_eq!(
            pair["end"]["plots"][site as usize]["im"],
            "IMPROVEMENT_MINE"
        );
        let plot = PlotId::new(site);
        w.transfer_territory(city, plot);
        w.set_feature(plot, Feature::None);
        w.set_improvement(plot, c6_core::ImprovementKind::Mine);
    };
    let complete = |w: &mut WorldMut<'_>, n: usize, k, site| {
        districts::complete(w, cities[n], &records[n], k, site);
    };
    let mut newton = None;
    let mut james = None;
    let is_moment = |turn: u32, key: &str| {
        pair["gaul_moments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["turn"] == turn && m["kind"] == key)
    };
    assert!(is_moment(90, "MOMENT_GAME_ERA_STARTED_WITH_GOLDEN_AGE"));
    w.edit_age(A, |a| {
        a.age = Age::Golden;
        a.dedications.insert(Dedication::FreeInquiry as usize);
    });
    // Retain the observed yield rates independently of the unknown
    // amenities, including after the government change.

    for t in 97..=120usize {
        w.set_turn(t as u32);
        for &city in cities {
            w.edit_city(city, |c| c.luxury_amenities = 10);
        }
        if t >= 109 {
            credits::run(w, pair, t, cities, &history, project);
        }
        match t {
            97 => {
                assert_eq!(
                    pair["graphs"]["TOTALDISTRICTSBUILT"][6],
                    serde_json::json!([97, 1.0])
                );
                complete(w, 3, DistrictKind::Campus, 3262);
                staff(
                    w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3594, 3175, 3509],
                );
                staff(w, second, &[3504, 3337, 3085, 3507, 3253, 3420, 3506]);
                staff(w, fourth, &[3179, 3014, 3097, 3012, 3011]);
            }
            98 => staff(w, fourth, &[3179, 3014, 3097, 3012, 3011, 3177]),
            99 => staff(w, third, &[3008, 2840, 3007, 2923, 2757, 3091]),
            100 => staff(
                w,
                capital,
                &[3342, 3426, 3596, 3425, 3260, 3261, 3509, 3175, 3597],
            ),
            101 => {
                w.add_city_building(capital, BuildingKind::University);
                mine(w, fourth, 3012);
            }
            102 => staff(w, fifth, &[3286, 3203]),
            103 => {
                for site in [2926, 2927] {
                    mine(w, fourth, site);
                }
                staff(w, fourth, &[3179, 3012, 2926, 2927, 3011, 3177]);
            }
            104 => {
                w.add_city_building(fourth, BuildingKind::Library);
                mine(w, capital, 3509);
                staff(
                    w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3509, 3176, 3594],
                );
                for site in [2928, 2843] {
                    mine(w, fourth, site);
                }
                staff(w, fourth, &[3179, 3012, 2926, 2927, 2928, 2843]);
                mine(w, fifth, 3203);
            }
            105 => {
                w.add_city_building(second, BuildingKind::University);
                mine(w, second, 3421);
                staff(w, second, &[3504, 3337, 3085, 3507, 3253, 3420, 3506, 3421]);
                mine(w, third, 3091);
                w.add_city_building(fifth, BuildingKind::Monument);
            }
            106 => {
                staff(w, third, &[3008, 2840, 3007, 2923, 2757, 3091, 2758]);
                staff(w, fifth, &[3286, 3202]);
            }
            107 => staff(w, fourth, &[3179, 3012, 2926, 2927, 2928]),
            108 => {
                w.add_city_building(capital, BuildingKind::Workshop);
                staff(w, fourth, &[3179, 3012, 2926, 2927, 2928, 2843]);
            }
            109 => {
                assert!(is_moment(109, "MOMENT_CITY_SIZE_SMALL_FIRST"));
                // Supply the last 12 Food deficit and use the reported intake.
                assert_eq!(history[0]["Food"]["109"], 27);
                w.edit_city(capital, |c| {
                    c.food_stored = economy::food_threshold_hundredths(9) - 1200;
                    c.food_fraction = 0;
                });
                // The project changes live income, so growth samples the
                // tiles again. Swap four Plains jobs for Grassland hills.
                assign(
                    w,
                    capital,
                    &[3342, 3426, 3511, 3512, 3260, 3261, 3429, 3176, 3597],
                );
                let mut opening = economy::opening_yields(
                    &mut crate::modifiers::YieldBatch::new(r, w.state()),
                    capital,
                );
                credits::production(&mut opening, history[0], t, 38);
                assert_eq!(opening.food_q8, 27 * 256);
                let step =
                    economy::settle_opening(w, capital, opening, crate::Activation::Live).unwrap();
                assert_eq!(step.food_change_q8, 9 * 345);
                assert!(
                    w.state()
                        .history()
                        .contains(&(A, crate::state::MomentKey::CitySize(10)))
                );
                assign(
                    w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3509, 3176, 3594, 3512],
                );
                staff(w, fifth, &[3286, 3202, 3203]);
            }
            110 => w.add_city_building(second, BuildingKind::Workshop),
            111 => w.add_city_building(fifth, BuildingKind::Granary),
            112 => {
                assert!(is_moment(
                    112,
                    "MOMENT_GOVERNMENT_ENACTED_TIER_2_FIRST_IN_WORLD"
                ));
                w.player_mut(A)
                    .unwrap()
                    .set_government(c6_core::GovernmentKind::MerchantRepublic);
            }
            113 => {
                mine(w, third, 2758);
                staff(w, third, &[3008, 2840, 3007, 2923, 2757, 3091, 2758, 2838]);
            }
            114 => {
                assert_eq!(
                    pair["graphs"]["TOTALDISTRICTSBUILT"][7],
                    serde_json::json!([114, 2.0])
                );
                w.add_city_building(third, BuildingKind::University);
                w.transfer_territory(capital, PlotId::new(3430));
                complete(w, 0, DistrictKind::Harbor, 3513);
                complete(w, 4, DistrictKind::Campus, 3290);
                staff(
                    w,
                    capital,
                    &[3342, 3426, 3596, 3425, 3260, 3261, 3509, 3176, 3594, 3512],
                );
                staff(w, fifth, &[3286, 3202, 3203]);
            }
            115 => {
                w.add_city_building(fourth, BuildingKind::University);
                staff(w, fourth, &[3179, 3012, 2926, 2927, 2928, 2843, 3177]);
            }
            116 => staff(
                w,
                second,
                &[3504, 3337, 3085, 3507, 3253, 3420, 3506, 3421, 3591],
            ),
            117 => {
                crate::progression::great_people::initialize(w);
                newton = Some(grants::recruit(w, pair, 0));
                staff(w, fifth, &[3286, 3202]);
            }
            118 => {
                james = Some(grants::recruit(w, pair, 1));
                assert_eq!(
                    pair["graphs"]["TOTALDISTRICTSBUILT"][8],
                    serde_json::json!([118, 1.0])
                );
                for site in [3171, 3257] {
                    mine(w, second, site);
                }
                w.transfer_territory(second, PlotId::new(3256));

                staff(
                    w,
                    second,
                    &[3504, 3337, 3085, 3507, 3253, 3420, 3506, 3421, 3591],
                );
                mine(w, fourth, 2844);
                staff(w, fourth, &[3179, 3012, 2926, 2927, 2928, 2843, 2844]);
                staff(w, fifth, &[3286, 3202, 3288]);
                w.edit_city(third, |c| {
                    c.queue.clear();
                    c.production_overflow = 0;
                    c.overflow_fraction = 0;
                });
                order(w, third, project);
            }
            119 => {
                w.add_city_building(capital, BuildingKind::Lighthouse);
                staff(
                    w,
                    capital,
                    &[
                        3342, 3426, 3596, 3425, 3260, 3261, 3509, 3176, 3594, 3512, 3511,
                    ],
                );
                staff(w, fourth, &[3179, 3012, 2926, 2927, 2928, 2843, 2844, 3177]);
            }
            120 => {
                assert_eq!(pair["governors"][4]["turn"], t);
                w.player_mut(A).unwrap().set_governor_titles(1);
                w.appoint_governor(A, c6_rules::GovernorKind::Reyna);
                assert_eq!(
                    pair["graphs"]["TOTALDISTRICTSBUILT"][9],
                    serde_json::json!([120, 1.0])
                );

                complete(w, 3, DistrictKind::Harbor, 3013);
                mine(w, fourth, 2845);
                // Replace one Mine with a non-Mine. Jade also supplies Culture.
                staff(w, fourth, &[3179, 3012, 2926, 2927, 2928, 2843, 3177, 2845]);
                staff(
                    w,
                    third,
                    &[3008, 2840, 3007, 2923, 2757, 3091, 2758, 2838, 3092],
                );
                let minors: Vec<_> = w
                    .state()
                    .players()
                    .iter()
                    .filter_map(|(id, p)| {
                        matches!(p.city_state, Some(CityState::Fez | CityState::Bologna))
                            .then_some(id)
                    })
                    .collect();
                for id in minors {
                    w.add_envoys(A, id, 2);
                }
                grants::activate(w, newton.unwrap(), pair, 4, 3290, 120);
                staff(w, fifth, &[3286, 3202, 3288]);
            }
            _ => {}
        }
        if t >= 118 {
            let mut opening = economy::opening_yields(
                &mut crate::modifiers::YieldBatch::new(r, w.state()),
                third,
            );
            assert_eq!(history[2]["Production"][t.to_string()], 26);
            // Test a base of 22 with the Ecstatic bonus. Grants convert
            // 15% of production with the fraction truncated in Q8.
            opening.production_q8 = 22 * 256 * 120 / 100;
            opening.overflow_cap_q8 = opening.production_q8;
            let step = economy::settle_opening(w, third, opening, crate::Activation::Live).unwrap();
            assert!(step.completed.is_none());
            assert_eq!(
                w.state().cities().get(third).unwrap().project_yields_q8
                    [c6_rules::ProjectYield::Science as usize],
                1003
            );
        }
        if t == 120 {
            // Newton's buildings trigger a luxury distribution.
            for &city in cities {
                w.edit_city(city, |c| c.luxury_amenities = 10);
            }
        }
        sample(pair, w, cities, t + 1);
    }
    petra::continue_history(pair, w, cities, project, james.unwrap());
}

fn sample(pair: &Value, w: &WorldMut<'_>, cities: &[CityId], sample: usize) {
    let r = stock_rules();
    let mut total = economy::IncomeQ8::default();
    for (n, &city) in cities.iter().enumerate() {
        let c = w.state().cities().get(city).unwrap();
        let y = economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), city)
            .income;
        total += y;
        for (k, v) in [
            ("Population", i64::from(c.population)),
            ("Science", y.science / 256),
            ("Culture", y.culture / 256),
            ("Faith", y.faith / 256),
        ] {
            let expected = &report(pair, &pair["cities"][n])[k][sample.to_string()];
            if n == 2 && sample == 128 && k == "Science" {
                // No source for the initial excess credit is recorded.
                assert_eq!((*expected).as_i64().unwrap() - v, 9);
                continue;
            }
            assert_eq!(*expected, v, "T{sample} city {n} {k}");
        }
    }
    for (key, v) in [
        ("SCIENCEPERTURN", total.science),
        ("CULTURE", total.culture),
        ("FAITHPERTURN", total.faith),
    ] {
        let expected = pair["graphs"][key][sample - 1][1].as_f64().unwrap() * 256.;
        if sample == 128 && key == "SCIENCEPERTURN" {
            assert_eq!(expected as i64 - v, 2343);
            continue;
        }
        assert_eq!(expected, v as f64, "T{sample} {key}");
    }
}
