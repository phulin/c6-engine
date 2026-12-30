//! City Religion v5 keeps the previous estimate through some pressure changes.
use super::*;
use crate::progression::religion;
use c6_core::{CityId, ReligionId};
use crate::state::{NextReligion, Religion};

fn register(w: &mut WorldMut<'_>, founder: u32, holy_city: CityId) -> ReligionId {
    w.register_religion(Religion {
        id: ReligionId::NONE,
        founder: PlayerId::new(founder),
        holy_city,
        founder_belief: c6_core::BeliefId::NONE,
        follower_belief: c6_core::BeliefId::NONE,
        worship: None,
        enhancer: None,
    })
}

#[test]
#[ignore = "requires volcanoes_227.py"]
fn gotm_227_conversion_forecast() {
    check_forecasts(false);
}

#[test]
#[ignore = "requires volcanoes_227.py"]
fn gotm_227_holy_site_forecasts() {
    check_forecasts(true);
}

fn check_forecasts(include_neighbors: bool) {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // The Catholic holy city is restored below for the wider control.
    let faiths = [
        ("CATHOLICISM", 3),
        ("PROTESTANTISM", 2),
        ("JUDAISM", 6),
        ("ZOROASTRIANISM", 7),
        ("BUDDHISM", 1),
    ]
    .map(|(name, owner)| (name, register(&mut w, owner, CityId::NONE)));
    let key = |v: &Value| {
        v.as_str()
            .map(|name| faiths.iter().find(|(k, _)| *k == name).unwrap().1)
    };
    let mut forecasts = 0;
    for (site, record) in pair["religion"].as_object().unwrap() {
        let plot = site.parse::<u32>().unwrap();
        let entity = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["plot"] == plot && !e["Population"]["221"].is_null())
            .unwrap();
        let owner = PlayerId::new(num(&entity["owner"]));
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        );
        let rows = record["rows"].as_array().unwrap();
        let secular = &rows[0];
        assert!(secular[0].is_null());
        assert_eq!(
            secular[3],
            w.state()
                .cities()
                .get(id)
                .unwrap()
                .initiated(ReligionId::NONE)
        );
        w.edit_city(id, |c| {
            c.population = num(&entity["Population"]["221"]) as u16
        });
        w.edit_city(id, |c| {
            c.faiths.clear();
            for row in rows {
                c.add_pressure_q8(
                    key(&row[0]).unwrap_or(ReligionId::NONE),
                    num(&row[2]) as i32,
                );
            }
        });
        let c = w.state().cities().get(id).unwrap();
        assert_eq!(c.majority_religion(), key(&record["majority"]), "{plot}");
        for row in rows {
            assert_eq!(
                row[1],
                c.followers(key(&row[0]).unwrap_or(ReligionId::NONE)),
                "{plot}"
            );
        }
        forecasts += usize::from(key(&record["upcoming"]).is_some());
    }
    assert_eq!((w.state().cities().len(), forecasts), (17, 6));
    if include_neighbors {
        let minors = pair["minor_imports"].as_array().unwrap();
        for _ in minors {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::CityState,
                w.state().board().plot_count(),
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                i.chiefdom,
            ));
        }
        for (site, record) in pair["pressure_neighbors"].as_object().unwrap() {
            let plot = site.parse::<u32>().unwrap();
            let owner = if let Some(owner) = record["owner"].as_u64() {
                owner as u32
            } else {
                8 + minors.iter().position(|c| c["center"] == plot).unwrap() as u32
            };
            let id = crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                PlayerId::new(owner),
                UnitId::NONE,
                PlotId::new(plot),
                String::new(),
            );
            // Only the source majority enters the estimate.
            if let Some(majority) = key(&record["majority"]) {
                w.edit_city(id, |c| c.found_religion(majority));
            }
            if plot == num(&pair["catholic_holy_city"]) {
                w.edit_religion(faiths[0].1, |r| r.holy_city = id);
            }
            if let Some(site) = record["holy_site"].as_u64() {
                let plot = PlotId::new(site as u32);
                w.transfer_territory(id, plot);
                economy::complete_item(
                    r,
                    &mut w,
                    id,
                    ProductionItem::District {
                        kind: i.holy_site,
                        plot,
                    },
                );
            }
        }
        let cities = w.state().players().get(A).unwrap().cities.clone();
        governors::restore(&pair, &mut w, &cities);
        assert_eq!(pair["religion"]["3338"]["pressure_modifier"], 100);
        let lookup = |s: &GameState, plot| s.city_at_plot(PlotId::new(plot)).unwrap().0;
        let routes = pair["pressure_routes"].as_array().unwrap();
        assert_eq!(routes.len(), 5);
        for route in routes {
            let path: Vec<_> = route["path"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| PlotId::new(num(v)))
                .collect();
            let origin = w.state().city_at_plot(path[0]).unwrap().1;
            // Only active endpoints enter pressure. No trader movement is simulated.
            w.add_trade_route(crate::state::TradeRoute {
                owner: origin.owner,
                origin: origin.id,
                destination: w.state().city_at_plot(*path.last().unwrap()).unwrap().0,
                path,
                started_turn: num(&route["turn"]),
                turns_remaining: 1,
                trader_unit: UnitId::NONE,
            });
        }
        for (from, to, rate) in [
            (3338, 2924, 512),
            (2329, 2924, 1024),
            (1992, 2924, 128),
            (3583, 3670, 768),
            (2417, 3670, 128),
            (2656, 3670, 128),
            (1675, 3670, 128),
            (2992, 3670, 256),
        ] {
            let s = w.state();
            assert_eq!(
                religion::city_pressure_q8(r, s, lookup(s, from), lookup(s, to)).map(|p| p.1),
                Some(rate),
                "{from} to {to}"
            );
        }
        religion::update_forecasts(r, &mut w);
        for (plot, turns) in [
            (3131, 76),
            (4335, 222),
            (3471, 395),
            (2924, 240),
            (2675, 45),
            (3670, 598),
        ] {
            let record = &pair["religion"][plot.to_string()];
            let city = w.state().city_at_plot(PlotId::new(plot)).unwrap().1;
            assert_eq!(record["turns"], turns);
            assert_eq!(
                city.next_religion,
                NextReligion::Conversion {
                    religion: key(&record["upcoming"]).unwrap(),
                    turns
                },
                "{plot}"
            );
        }
        return;
    }
    let target = w.state().city_at_plot(PlotId::new(3471)).unwrap().0;
    let mut sources: Vec<_> = w
        .state()
        .cities()
        .iter()
        .filter_map(|(id, c)| {
            religion::city_pressure_q8(r, w.state(), id, target).map(|v| (c.plot.index(), v))
        })
        .collect();
    sources.sort_by_key(|s| s.0);
    let buddhism = faiths[4].1;
    assert_eq!(
        sources,
        [
            (2634, (buddhism, 256)),
            (3131, (buddhism, 256)),
            (3461, (faiths[1].1, 256)),
            (3479, (buddhism, 256))
        ]
    );
    religion::update_forecasts(r, &mut w);
    let record = &pair["religion"]["3471"];
    assert_eq!(record["turns"], 395);
    assert_eq!(
        w.state().cities().get(target).unwrap().next_religion,
        NextReligion::Conversion {
            religion: key(&record["upcoming"]).unwrap(),
            turns: num(&record["turns"]) as i32
        }
    );
}

#[test]
fn conversion_forecast_waits_for_refresh_and_requires_more_than_half() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(30, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            180,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
    }
    let [home, target, rival, far] = [62, 67, 72, 87].map(|p| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(p),
            String::new(),
        )
    });
    let a = register(&mut w, 0, home);
    let b = register(&mut w, 1, rival);
    w.edit_city(home, |c| c.found_religion(a));
    let read = |w: &WorldMut<'_>, id| w.state().cities().get(id).unwrap().next_religion;
    religion::update_forecasts(r, &mut w);
    let estimate = NextReligion::Conversion {
        religion: a,
        turns: 13,
    };
    assert_eq!(read(&w, target), estimate);
    // A direct change without a new follower leaves the last reading.
    religion::benefits::change(r, &mut w, target, |c| c.add_religion_pressure(a, 2));
    assert_eq!(read(&w, target), estimate);
    religion::settle_pressure(r, &mut w, A);
    assert_eq!(read(&w, target), NextReligion::Pending);
    religion::update_forecasts(r, &mut w);
    assert_eq!(
        read(&w, target),
        NextReligion::Conversion {
            religion: a,
            turns: 12
        }
    );
    religion::benefits::change(r, &mut w, rival, |c| c.found_religion(b));
    assert_eq!(read(&w, target), NextReligion::Pending);
    religion::update_forecasts(r, &mut w);
    assert_eq!(read(&w, target), NextReligion::None);
    religion::benefits::change_population(r, &mut w, target, 2);
    assert_eq!(read(&w, home), NextReligion::Pending);
    assert_eq!(read(&w, far), NextReligion::None);
}

#[test]
fn first_conversion_scores_before_six_city_inspiration_and_reports_both_changes() {
    use crate::state::Report;
    use crate::state::reports::CityReligionChange::*;
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(32, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            192,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
    }
    let b = PlayerId::new(1);
    let cities = [66, 71, 76, 81, 86, 91].map(|plot| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            if plot == 91 { b } else { A },
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        )
    });
    let target = cities[5];
    let faith = register(&mut w, 0, cities[0]);
    for &city in &cities[..5] {
        w.edit_city(city, |c| c.found_religion(faith));
    }
    w.set_war(A, b, true);
    w.edit_age(A, |a| {
        a.age = c6_rules::Age::Normal;
        a.dedications
            .insert(c6_rules::Dedication::ExodusOfTheEvangelists as usize);
    });
    let mut conversion = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut conversion);
    religion::benefits::change(r, &mut w, target, |c| c.add_religion_pressure(faith, 100));
    // Further pressure with unchanged leading followers is silent.
    religion::benefits::change(r, &mut w, target, |c| c.add_religion_pressure(faith, 1));
    let progress = w.take_progress().collect::<Vec<_>>();
    assert!(
        matches!(
            progress.as_slice(),
            [
                Report::EraScoreAwarded { points: 2, .. },
                Report::EraScoreAwarded { points: 3, .. },
                Report::ResearchBoosted { .. },
                ..
            ]
        ),
        "{progress:?}"
    );
    let reports = |d: &crate::SimRuntime| {
        let mut events = Vec::new();
        crate::engine::turn::income::report_city_changes(&d.reports().cities, &mut events);
        events
            .into_iter()
            .filter_map(|ev| match ev {
                GameEvent::CityReligion(row) if row.city == target => Some(row.change),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(reports(&context), [Religion(None), Followers]);
    assert_eq!(reports(&conversion), [Religion(Some(faith)), Followers]);
}
