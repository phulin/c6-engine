//! Display the final collections without guessing acquisition or transfer orders.
use super::*;
use crate::progression::works;
use crate::state::{
    archaeology::{Artifact, Record, Source},
    works::{Authorship, Slot, Venue, Work},
};
use c6_rules::{Era, WorkKind, great_people::individuals, works::WorkId};

fn work(row: &Value, slot: Slot) -> Work {
    let origin = PlayerId::new(num(&row["origin"]) as _);
    let turn = num(&row["turn"]);
    let authorship = row["person"].as_str().map(|name| {
        let person = individuals()
            .find(|(_, d)| d.key == name)
            .unwrap_or_else(|| panic!("{name}"))
            .0;
        Authorship {
            id: WorkId {
                person,
                ordinal: num(&row["ordinal"]) as u8,
            },
            origin,
            turn,
        }
    });
    let relic = row["relic"].as_u64().map(|n| n as u8);
    let artifact = row["artifact"].as_u64().map(|_| find(row));
    let kind = if let Some(a) = authorship {
        a.id.object().unwrap().kind()
    } else if relic.is_some() {
        WorkKind::Relic
    } else {
        WorkKind::Artifact
    };
    Work {
        authorship,
        relic,
        artifact,
        kind,
        creator: UnitId::NONE,
        slot,
        movable_on: turn + if kind == WorkKind::Art { 10 } else { 0 },
    }
}

fn restored() -> (Value, GameState) {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let mut state = final_map(&d);
    let (r, ids) = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let actor = PlayerId::new(0);
    let mut p = w.player_mut(actor).unwrap();
    p.insert_tech(ids.flight);
    p.insert_tech(ids.computers);
    p.set_era(Era::Information);
    p.insert_tech(ids.printing);
    for key in ["satellite_broadcasts", "heritage_tourism"] {
        p.active_policies_mut()
            .push(r.policies.iter().find(|p| p.key == key).unwrap().kind);
    }
    let mut displayed = 0;
    for c in d["cities"].as_array().unwrap() {
        let center = num(&c["plot"]);
        let (city, _) = w.state().city_at_plot(PlotId::new(center)).unwrap();
        w.edit_city(city, |row| row.population = num(&c["pop"]) as u16);
        let Some(collections) = c["collections"].as_object() else {
            continue;
        };
        for key in c["buildings"].as_array().unwrap() {
            let key = key
                .as_str()
                .unwrap()
                .strip_prefix("BUILDING_")
                .unwrap()
                .to_ascii_lowercase();
            let key = match key.as_str() {
                "walls" => "ancient_walls",
                "castle" => "medieval_walls",
                k => k,
            };
            if !collections.contains_key(key)
                && !matches!(
                    key,
                    "ancient_walls"
                        | "medieval_walls"
                        | "arena"
                        | "stadium"
                        | "ferris_wheel"
                        | "aquatics_center"
                )
            {
                continue;
            }
            let b = r.buildings.iter().find(|b| b.key == key).unwrap().kind;
            if key == "bank" {
                w.edit_city(city, |row| row.medici_bank = Some(b));
            }
            if !w.state().cities().get(city).unwrap().has_building(b) {
                crate::economy::create_building(r, &mut w, city, b);
            }
        }
        w.edit_city(city, |c| c.refresh_power_demand(r));
        for (key, rows) in collections {
            let venue = if let Some(b) = r.buildings.iter().find(|b| b.key == *key) {
                Venue::Building(b.kind)
            } else {
                Venue::Wonder(r.wonders.iter().find(|b| b.key == *key).unwrap().kind)
            };
            let slots = works::city_slots(r, w.state(), w.state().cities().get(city).unwrap())
                .filter(|s| s.venue == venue)
                .collect::<Vec<_>>();
            let rows = rows.as_array().unwrap();
            assert_eq!(slots.len(), rows.len(), "{center} {key}");
            for (slot, row) in slots
                .into_iter()
                .zip(rows)
                .filter(|(_, row)| !row.is_null())
            {
                let displayed_work = work(row, slot);
                assert!(works::compatible(
                    r,
                    w.state(),
                    w.state().cities().get(city).unwrap(),
                    slot,
                    &displayed_work
                ));
                w.edit_works(city, |v| v.push(displayed_work));
                displayed += 1;
            }
        }
    }
    assert_eq!(displayed, 73);
    (d, state)
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_works_city_totals_and_recorded_theaters() {
    let (d, mut state) = restored();
    let (r, _) = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let mut centers = 0;
    for e in d["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["owner"] == 0)
    {
        let center = num(&e["plot"]);
        let (city, _) = w.state().city_at_plot(PlotId::new(center)).unwrap();
        let actual = culture::city_tourism_per_turn(r, w.state(), city).unwrap();
        assert_eq!(e["Tourism"]["203"], actual, "center {center}");
        centers += 1;
    }
    assert_eq!(centers, 15);
    assert_eq!(culture::player_tourism_per_turn(r, w.state(), actor), 1292);
    culture::settle_tourism(r, &mut w, actor);
    // In the controlled turn, the two Amphitheaters contribute 8 each
    // before Computers. The themed Art Museum on 3829 adds another 18.
    for (plot, amount, turns) in [(3829, 32, 5), (4340, 10, 1)] {
        let row = w
            .state()
            .players()
            .get(actor)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|row| row.plot == PlotId::new(plot))
            .unwrap();
        assert_eq!(row.lifetime, amount);
        assert_eq!(d["tourism_lifetime"][plot.to_string()], amount * turns);
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_works_counterfactual_tange_theater() {
    let (_, mut state) = restored();
    let (r, _) = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = w.state().city_at_plot(PlotId::new(3662)).unwrap().0;
    let theater = PlotId::new(3829);
    let district = w.state().board().district(theater).unwrap();
    // Supply only the Theater Square component of Tange's effect. The
    // Eiffel Tower on 3746 contributes +2 adjacency. No activation is inferred.
    w.edit_great_people(|gp| gp.adjacency_tourism.push(district));
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), city), Some(61));
    let actor = PlayerId::new(0);
    culture::settle_tourism(r, &mut w, actor);
    let row = w
        .state()
        .players()
        .get(actor)
        .unwrap()
        .tourism
        .locations
        .iter()
        .find(|row| row.plot == theater)
        .unwrap();
    assert_eq!(row.lifetime, 32);
}

#[test]
fn tange_adjacency_alone_does_not_create_a_tourist_location() {
    let (mut state, actor, city) = grassland_city();
    let (r, ids) = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let center = w.state().cities().get(city).unwrap().districts[0];
    let mut square = *w.state().districts().get(center).unwrap();
    square.kind = ids.theater_square;
    square.plot = PlotId::new(41);
    let district = w.insert_district(square);
    let wonder = PlotId::new(31);
    w.set_terrain(wonder, Terrain::Desert, false);
    w.complete_wonder(ids.pyramids, city, wonder);
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), city), Some(2));
    w.edit_great_people(|gp| gp.adjacency_tourism.push(district));
    assert_eq!(culture::city_tourism_per_turn(r, w.state(), city), Some(4));
    culture::settle_tourism(r, &mut w, actor);
    let rows = &w.state().players().get(actor).unwrap().tourism.locations;
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].plot, rows[0].lifetime), (wonder, 2));
}

#[path = "government_228.rs"]
mod government_228;

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_tourists_and_concert_history() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    // No cities during the recomputation, so there is no new tourism.
    let mut state = load_map(&d, "end", Leader::BullMoose);
    let (r, ids) = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(203);
    let rows = d["major_culture"].as_array().unwrap();
    assert_eq!(w.state().starting_majors(), 8);
    for (i, row) in rows.iter().enumerate() {
        let actor = PlayerId::new(i as _);
        for j in 0..i {
            w.set_met(actor, PlayerId::new(j as _));
        }
        let mut p = w.player_mut(actor).unwrap();
        p.set_lifetime_culture_precise(i64::from(num(&row["lifetime_q8"])) * 25);
        p.tourism_mut().from.resize(8, Default::default());
        for j in 0..8 {
            let ticks = num(&row["tourism_q8"][j]);
            p.cumulative_tourism_mut()[j] = i64::from(ticks / 256);
            p.tourism_mut().from[j].fraction_q8 = ticks as u8;
        }
    }
    for i in 0..8 {
        culture::settle_tourism(r, &mut w, PlayerId::new(i));
    }
    // The first pass builds departures incrementally. Sample again at
    // fixed final domestic counts, still without any additional output.
    for i in 0..8 {
        culture::settle_tourism(r, &mut w, PlayerId::new(i));
    }
    let s = w.state();
    for (i, row) in rows.iter().enumerate() {
        let actor = PlayerId::new(i as _);
        let p = s.players().get(actor).unwrap();
        for j in 0..8 {
            assert_eq!(p.tourism.from[j].visitors as u32, num(&row["visitors"][j]));
        }
        assert_eq!(
            culture::domestic_tourists(s, actor),
            i64::from(num(&row["domestic"]))
        );
    }
    let actor = PlayerId::new(0);
    assert_eq!(culture::visiting_tourists(s, actor), 197);
    assert_eq!(culture::domestic_tourists(s, PlayerId::new(7)), 189);
    assert_eq!(culture::evaluate_culture_victory(s).unwrap().winner, actor);

    // Hold the final domestic counts fixed. The last distribution already
    // has enough visitors for every American dominance flag. Earlier AI
    // visitor samples are unavailable for the eight positive timers.
    for (i, row) in rows.iter().enumerate() {
        let p = s.players().get(PlayerId::new(i as _)).unwrap();
        for j in 0..8 {
            let dominant = num(&row["dominant"][j]) == 1;
            assert_eq!(
                p.tourism.dominant_over.contains(j),
                dominant,
                "{i} over {j}"
            );
            if dominant {
                assert_eq!(
                    p.tourism.from[j].turns_until_dominant,
                    Some(num(&row["timers"][j]))
                );
            }
            if i == 0 && j != 0 {
                assert!(num(&row["last_visitors"]) > num(&rows[j]["domestic"]));
                assert!(dominant);
            }
        }
    }

    use crate::progression::concerts::{
        activation_plots, nearby_activation_plots, prepare, preview,
    };
    // Hold infrastructure fixed. The gossip gives dates, but no past inventories.
    let venues = d["concert_sites"].as_array().unwrap();
    let plots: Vec<_> = venues
        .iter()
        .map(|v| PlotId::new(num(&v["plot"])))
        .collect();
    w.player_mut(actor).unwrap().insert_tech(ids.shipbuilding);
    for site in venues.iter().chain(d["extra_venues"].as_array().unwrap()) {
        let plot = PlotId::new(num(&site["plot"]));
        let owner = PlayerId::new(num(&site["owner"]));
        w.set_open_borders(owner, actor, true);
        let center = PlotId::new(num(&site["center"]));
        let host = w
            .state()
            .city_at_plot(center)
            .map(|(id, _)| id)
            .unwrap_or_else(|| {
                crate::lifecycle::apply_found_city(
                    r,
                    ids,
                    &mut w,
                    owner,
                    UnitId::NONE,
                    center,
                    String::new(),
                )
            });
        w.transfer_territory(host, plot);
        let buildings = site["buildings"].as_array().unwrap();
        if site["kind"] == "wonder" {
            let kind = r
                .wonders
                .iter()
                .find(|d| buildings[0] == d.key)
                .unwrap()
                .kind;
            w.complete_wonder(kind, host, plot);
        } else {
            let center = w.state().cities().get(host).unwrap().districts[0];
            let mut district = *w.state().districts().get(center).unwrap();
            district.kind = match site["kind"].as_str().unwrap() {
                "campus" => ids.campus,
                "theater" => ids.theater_square,
                "entertainment_complex" => ids.entertainment_complex,
                _ => unreachable!(),
            };
            district.plot = plot;
            w.insert_district(district);
            for key in buildings {
                let building = r.buildings.iter().find(|b| *key == b.key).unwrap().kind;
                crate::economy::create_building(r, &mut w, host, building);
                assert_eq!(
                    w.state()
                        .cities()
                        .get(host)
                        .unwrap()
                        .building_plot(building),
                    Some(plot)
                );
            }
        }
    }
    w.update_player_sight(actor, |p, _, _| {
        for &plot in &plots {
            p.discovered.insert(plot.index());
        }
    });
    let kind = r
        .units
        .iter()
        .find(|u| u.promotion_class == c6_rules::UnitClass::RockBand)
        .unwrap()
        .kind;
    final_shows::check(w.state(), &d, kind);
    replay_shows(w.state().clone(), &d, kind);
    let mut played = 0;
    let mut offers = 0;
    for row in d["bands"].as_array().unwrap() {
        let history: Vec<_> = row["played"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| PlotId::new(num(p)))
            .collect();
        played += history.len();
        let current = PlotId::new(num(&row["plot"]));
        let unit = spawn_unit(r, &mut w, actor, kind, current, None);
        w.edit_unit(unit, |u| {
            for key in row["promotions"].as_array().unwrap() {
                let promotion = r.promotions.iter().find(|p| *key == p.key).unwrap();
                u.promotions.insert(promotion.kind.index());
            }
            u.movement = c6_core::MovementPoints::ZERO;
        });
        let mut p = w.player_mut(actor).unwrap();
        p.tourism_mut().bands.push(crate::state::works::Band {
            unit,
            name: row["name"].as_str().unwrap().to_owned(),
            level: num(&row["level"]) as i32,
            sales: num(&row["sales"]) as i32,
            max_level: false,
            max_promotions: false,
            played: history.clone(),
        });
        let s = w.state();
        assert!(prepare(r, s, actor, unit).is_none());
        let sites: Vec<_> = activation_plots(r, s, actor, unit).collect();
        for &plot in &plots {
            use crate::progression::concerts::{ConcertRequirement, status_at};
            let status = status_at(r, s, actor, unit, plot).unwrap();
            assert_eq!(
                status.unmet,
                history
                    .contains(&plot)
                    .then_some(ConcertRequirement::NotPlayed)
            );
            let offer = preview(r, s, actor, unit, plot);
            assert_eq!(
                offer.is_some(),
                !history.contains(&plot),
                "{current:?} at {plot:?}"
            );
            assert_eq!(sites.contains(&plot), offer.is_some());
            let Some(q) = offer else { continue };
            assert_eq!(status.base_tourism, q.base_tourism);
            assert_eq!(status.retirement_percent, q.retirement_percent());
            offers += 1;
            let base = match plot.index() {
                1007 | 1519 | 1799 if current.index() != 1573 => 500,
                1162 | 760 | 1185 | 921 | 1970 | 1882 | 1969 => 250,
                _ => 1000,
            };
            assert_eq!((q.base_tourism, q.sales), (base, num(&row["sales"]) as i32));
        }
        if current.index() == 2644 {
            let near: Vec<_> = nearby_activation_plots(r, s, actor, unit, 1).collect();
            assert_eq!(near, [current, PlotId::new(2643)]);
            let oracle = preview(r, s, actor, unit, current).unwrap();
            let theater = preview(r, s, actor, unit, near[1]).unwrap();
            assert_eq!((oracle.effective_level, theater.effective_level), (2, 1));
            assert_eq!(
                (oracle.retirement_percent(), theater.retirement_percent()),
                (37, 50)
            );
        }
    }
    assert_eq!((played, offers), (22, 90));
}

#[path = "final_shows_228.rs"]
mod final_shows;

/// Supply the observed results and places, without reverse engineering
/// rolls or routes. Promotions and city inventories are held at closing
/// values. Only the album sales, levels and played lists are compared.
fn replay_shows(mut state: GameState, d: &Value, kind: c6_core::UnitKind) {
    use crate::progression::concerts;
    let (r, _) = stock_rules();
    let actor = PlayerId::new(0);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // Two nearby cities from the same third party. With final locations
    // held fixed the share is paid only once.
    let neighbor = PlayerId::new(3);
    for plot in [1242, 1154] {
        assert!(
            d["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["owner"] == 3 && c["plot"] == plot && !c["Population"]["199"].is_null())
        );
        crate::lifecycle::apply_found_city(
            r,
            stock_rules().1,
            &mut w,
            neighbor,
            UnitId::NONE,
            PlotId::new(plot),
            String::new(),
        );
    }
    let mut units = Vec::new();
    let mut count = 0;
    let mut last = 0;
    for show in d["concerts"].as_array().unwrap() {
        let Some(plot) = show["plot"].as_u64() else {
            continue;
        };
        let plot = PlotId::new(plot as u32);
        w.set_turn(num(&show["turn"]));
        let name = show["name"].as_str().unwrap();
        let unit = if let Some(&(_, unit)) = units.iter().find(|&&(n, _)| n == name) {
            w.move_unit(unit, plot);
            w.edit_unit(unit, |u| {
                u.movement = c6_core::MovementPoints::from_whole(4)
            });
            unit
        } else {
            let unit = spawn_unit(r, &mut w, actor, kind, plot, None);
            let row = d["bands"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["name"] == name)
                .unwrap();
            w.edit_unit(unit, |u| {
                for key in row["promotions"].as_array().unwrap() {
                    let p = r.promotions.iter().find(|p| *key == p.key).unwrap();
                    u.promotions.insert(p.kind.index());
                }
            });
            w.player_mut(actor)
                .unwrap()
                .tourism_mut()
                .bands
                .push(crate::state::works::Band {
                    unit,
                    name: name.into(),
                    level: 1,
                    sales: 0,
                    max_level: false,
                    max_promotions: false,
                    played: vec![],
                });
            units.push((name, unit));
            unit
        };
        let q = concerts::prepare(r, w.state(), actor, unit).unwrap();
        let result = c6_rules::ConcertResult::STOCK[6 - num(&show["stars"]) as usize];
        let shared = |s: &GameState| s.players().get(actor).unwrap().cumulative_tourism[3];
        let before = shared(w.state());
        let event = concerts::resolve(r, &mut w, q, result);
        assert_eq!(
            shared(w.state()) - before,
            if name == "Epic Peacock" { 93 } else { 0 }
        );
        let crate::GameEvent::ConcertPerformed {
            tourism,
            retired: false,
            ..
        } = event
        else {
            panic!()
        };
        if show["turn"] == 203 {
            last += tourism;
        }
        assert!(w.state().units().get(unit).unwrap().movement.is_zero());
        assert_eq!(
            concerts::status_at(r, w.state(), actor, unit, plot)
                .unwrap()
                .unmet,
            Some(concerts::ConcertRequirement::NotPlayed)
        );
        count += 1;
    }
    // Fixed closing venues, no policy or competition bonus.
    assert_eq!((count, last), (22, 687 + 1750 + 812 + 1250));
    for b in &w.state().players().get(actor).unwrap().tourism.bands {
        let row = d["bands"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == b.name)
            .unwrap();
        assert_eq!(b.sales, row["sales"]);
        assert_eq!(b.level, row["level"]);
        assert_eq!(
            b.played.iter().map(|p| p.index()).collect::<Vec<_>>(),
            row["played"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| num(v) as usize)
                .collect::<Vec<_>>()
        );
    }
}

fn find(row: &Value) -> Artifact {
    let site = &row["site"];
    let era = |v: &Value| {
        [
            Era::Ancient,
            Era::Classical,
            Era::Medieval,
            Era::Renaissance,
            Era::Industrial,
        ][num(v) as usize]
    };
    let record = Record {
        plot: PlotId::new(num(&site["plot"])),
        actor: PlayerId::new(num(&site["actor"])),
        era: era(&site["era"]),
        opponent: site["other"]
            .as_u64()
            .map(|id| (PlayerId::new(id as u32), era(&site["target"]))),
        source: match num(&site["source"]) {
            1 => Source::Village,
            3 => Source::Battle,
            _ => panic!("unexpected source"),
        },
    };
    let kind = num(&row["artifact"]) as u8;
    assert_eq!(
        Some(record.oldest()),
        c6_rules::archaeology::artifact_era(kind)
    );
    Artifact {
        kind,
        origin: PlayerId::new(num(&row["origin"])),
        turn: num(&row["turn"]),
        site: record,
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_excavation_targets_and_classical_museum() {
    use crate::state::{archaeology::Excavation, intelligence::CitizenId};
    use crate::{progression::archaeology, world::spawn_unit};
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let pair: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    let d = r.archaeology.unwrap();
    let actor = PlayerId::new(0);
    let mut state = opening(&pair, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let center = PlotId::new(2741);
    let city = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        actor,
        UnitId::NONE,
        center,
        String::new(),
    );
    w.add_city_building(city, d.museum);
    w.player_mut(actor).unwrap().insert_civic(d.history);
    let city_row = pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["plot"] == 2741)
        .unwrap();
    let rows = city_row["collections"]["museum_artifact"]
        .as_array()
        .unwrap();
    // All three earlier Classical finds belong to the first two US excavators.
    let digs = pair["excavations"].as_array().unwrap();
    assert_eq!(digs.iter().filter(|row| row["excavator"] == 0).count(), 12);
    for row in digs {
        let artifact = find(row);
        if artifact.turn >= 182 || artifact.site.oldest() != Era::Classical {
            continue;
        }
        let citizen = match row["citizen"].as_str().unwrap() {
            "LOC_CITIZEN_AMERICA_MODERN_FEMALE_6" => CitizenId(35),
            "LOC_CITIZEN_AMERICA_MODERN_FEMALE_4" => CitizenId(33),
            _ => panic!("unexpected creator"),
        };
        w.edit_archaeology(|a| {
            a.excavations.push(Excavation {
                artifact,
                citizen,
                excavator: actor,
            })
        });
    }
    assert_eq!(
        &w.state().archaeology().definition_counts()[5..10],
        &[1, 1, 0, 1, 0]
    );
    let plots = [2089, 1837, 1667].map(PlotId::new);
    for (row, plot) in rows.iter().zip(plots) {
        let site = find(row).site;
        assert_eq!(site.plot, plot);
        assert_eq!(row["citizen"], "LOC_CITIZEN_AMERICA_MODERN_FEMALE_1");
        w.set_resource(plot, d.antiquity);
        w.edit_archaeology(|a| a.sites.push(site));
        w.update_player_sight(actor, |p, _, _| {
            p.discovered.insert(plot.index());
        });
    }
    // Supply the arrivals, knowledge of the three sites and the final venue.
    // The save does not record travel, attribution dates or intermediate swaps.
    let unit = spawn_unit(r, &mut w, actor, d.archaeologist, plots[0], None);
    archaeology::assign(r, &mut w, city, d.archaeologist, unit);
    w.edit_archaeology(|a| a.assignments[0].citizen = CitizenId(30));
    let targets = |s: &GameState, range| {
        archaeology::activation_plots(r, s, actor, unit, range).collect::<Vec<_>>()
    };
    assert_eq!(targets(w.state(), Some(3)), [plots[0], plots[1]]);
    for (i, row) in rows.iter().enumerate() {
        let expected = find(row);
        assert_eq!(expected.turn, [182, 184, 186][i]);
        w.set_turn(expected.turn);
        if i > 0 {
            w.move_unit(unit, plots[i]);
        }
        assert_eq!(
            targets(w.state(), None),
            plots[i..].iter().rev().copied().collect::<Vec<_>>()
        );
        let site = archaeology::extractable(r, w.state(), actor, unit).unwrap();
        // Representative rolls among two unused definitions, one, then all five.
        *w.gameplay_rng() = c6_core::StockRng::from_seed([0, 0, 1][i]);
        let mut events = Vec::new();
        archaeology::extract(r, &mut w, actor, unit, site, &mut events);
        assert_eq!(targets(w.state(), None).len(), 2 - i);
        assert!(archaeology::choices(w.state(), actor).any(|p| p == expected.origin));
        let work = archaeology::choose(r, &mut w, actor, expected.origin, &mut events).unwrap();
        assert_eq!(work.artifact, Some(expected));
        assert_eq!(work.slot.index as usize, i);
        assert_eq!(
            works::themed(r, w.state().cities().get(city).unwrap(), work.slot.venue),
            i == 2
        );
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_museum_progress_and_artifact_exchanges() {
    let (pair, mut state) = restored();
    let (r, _) = stock_rules();
    let actor = PlayerId::new(0);
    let museum = r.archaeology.unwrap().museum;
    let art = r
        .buildings
        .iter()
        .find(|b| b.key == "museum_art")
        .unwrap()
        .kind;
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(num(&pair["end"]["turn"]));
    let city = |s: &GameState, q| s.city_at_plot(PlotId::new(q)).unwrap().0;
    let progress = |s: &GameState, q, b| {
        works::museum_progress(r, s, s.cities().get(city(s, q)).unwrap(), b).unwrap()
    };
    let mut slots = Vec::new();
    for (q, turns, matching) in [
        (2912, [171, 161, 176], 1),
        (2741, [182, 184, 186], 3),
        (2578, [149, 197, 173], 3),
        (3329, [191, 193, 155], 1),
    ] {
        let s = w.state();
        let id = city(s, q);
        let result = progress(s, q, museum);
        assert_eq!(
            (
                result.occupied,
                result.slots,
                result.matching,
                result.themed
            ),
            (3, 3, matching, matching == 3)
        );
        for (index, turn) in turns.into_iter().enumerate() {
            let slot = Slot {
                city: id,
                venue: Venue::Building(museum),
                index: index as u8,
            };
            let row = pair["excavations"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["excavator"] == 0 && row["turn"] == turn)
                .unwrap();
            let artifact = find(row);
            if turn == 149 {
                assert_eq!(artifact.site.plot, PlotId::new(2987));
            }
            let work = s
                .cities()
                .get(id)
                .unwrap()
                .works
                .iter()
                .find(|w| w.slot == slot)
                .unwrap();
            assert_eq!(work.artifact, Some(artifact));
            assert_eq!(
                works::move_status(r, s, actor, slot),
                Some(works::MoveStatus::Available)
            );
            slots.push(slot);
        }
    }
    for (q, matching) in [
        (2905, 3),
        (3662, 3),
        (3586, 3),
        (3657, 3),
        (3151, 2),
        (3750, 3),
        (4090, 0),
        (4009, 3),
    ] {
        let result = progress(w.state(), q, art);
        assert_eq!((result.matching, result.themed), (matching, matching == 3));
    }
    for &from in &slots {
        for &to in &slots {
            assert_eq!(
                works::validate(r, w.state(), actor, works::Order::Move { from, to }).is_ok(),
                from != to
            );
        }
    }
    // Counterfactual at the finish. Removing the repeated origin at 3329
    // makes both Ancient artifacts count, despite the intervening Industrial one.
    let order = works::Order::Move {
        from: slots[1],
        to: slots[10],
    };
    works::apply(r, &mut w, order, &mut Vec::new());
    assert_eq!(progress(w.state(), 3329, museum).matching, 2);
    works::apply(r, &mut w, order, &mut Vec::new());
    assert_eq!(progress(w.state(), 3329, museum).matching, 1);
}
