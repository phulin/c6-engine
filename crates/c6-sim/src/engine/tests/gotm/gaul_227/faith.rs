//! City Religion v5 keeps the previous estimate through some pressure changes.
use super::*;
use crate::progression::religion;
use c6_core::{CityId, ReligionId};
use c6_state::{NextReligion, Religion};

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

fn check_forecasts(include_minors: bool) {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    // Omit distant holy cities and belief modifiers. The four neighboring
    // sources in this control are ordinary cities without a trade link.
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
    if include_minors {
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
            let owner = if plot == 2288 {
                2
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
            w.edit_city(id, |c| c.found_religion(key(&record["majority"]).unwrap()));
            if let Some(site) = record["holy_site"].as_u64() {
                let plot = PlotId::new(site as u32);
                w.transfer_territory(id, plot);
                let rt = SimRuntime::rebuild(w.state());
                economy::complete_item(
                    r,
                    &mut w,
                    &rt,
                    id,
                    ProductionItem::District {
                        kind: i.holy_site,
                        plot,
                    },
                );
            }
        }
        religion::update_forecasts(r, &mut w);
        for (plot, turns) in [(3131, 76), (4335, 222)] {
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
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
