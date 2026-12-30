//! The award timeline and building counters are observations. Balances,
//! activation sites, movement and the cause of each pair are inputs.
use super::*;
use c6_core::{BuildingKind, DistrictKind, UnitKind};
mod coal;
use crate::progression::great_people as gp;
use c6_core::{CityId, MovementPoints};
use c6_rules::great_people::individuals;

pub(super) fn recruit(w: &mut WorldMut<'_>, pair: &Value, index: usize) -> UnitId {
    let r = stock_rules();
    let row = &pair["awards"][index];
    let turn = num(&row[0]);
    assert_eq!(row[1], 0);
    assert_eq!(
        pair["graphs"]["GREATPEOPLEEARNED"][index],
        serde_json::json!([turn, 1.0])
    );
    w.set_turn(turn);
    let (person, def) = individuals().find(|(_, d)| row[2] == d.key).unwrap();
    let cost = num(&row[3]) as i32;
    {
        let g = w.great_people_mut();
        let offer = g.current[def.class as usize].as_mut().unwrap();
        offer.person = person;
        offer.cost = cost;
    };
    w.change_person_points(A, def.class, cost * 100);
    let order = gp::Order::Recruit(person);
    let prepared = order.cost(r, w.state(), A).unwrap();
    order.apply(w, A, prepared);
    let past = w.state().great_people().past.last().unwrap();
    assert_eq!((past.turn, past.person), (turn, person));
    past.recipient.unwrap().1
}

fn found(w: &mut WorldMut<'_>, record: &Value) -> CityId {
    w.set_turn(num(&record["founded"]));
    crate::lifecycle::apply_found_city(
        w,
        A,
        UnitId::NONE,
        PlotId::new(num(&record["plot"])),
        String::new(),
    )
}

pub(super) fn activate(
    w: &mut WorldMut<'_>,
    unit: UnitId,
    pair: &Value,
    index: usize,
    site: u32,
    turn: u32,
) {
    let r = stock_rules();
    let record = &pair["cities"][index];
    let city = w
        .state()
        .city_at_plot(PlotId::new(num(&record["plot"])))
        .unwrap()
        .0;
    let plot = PlotId::new(site);
    let counts = &report(pair, record)["BuildingsConstructed"];
    w.set_turn(turn);
    let mut before = num(&counts[turn.to_string()]) as usize;
    // The last interval also contains a Granary before the two defenses.
    if site == 3670 {
        assert_eq!(record["building_keys"][before], "BUILDING_GRANARY");
        w.add_city_building(city, BuildingKind::Granary);
        before += 1;
    }
    assert_eq!(counts[(turn + 1).to_string()], before + 2);
    let keys = &record["building_keys"];
    let expected = if plot == w.state().cities().get(city).unwrap().plot {
        assert_eq!(keys[before], "BUILDING_CASTLE");
        assert_eq!(keys[before + 1], "BUILDING_WALLS");
        [BuildingKind::MedievalWalls, BuildingKind::AncientWalls]
    } else {
        assert_eq!(keys[before], "BUILDING_LIBRARY");
        assert_eq!(keys[before + 1], "BUILDING_UNIVERSITY");
        [BuildingKind::Library, BuildingKind::University]
    };
    w.move_unit(unit, plot);
    w.edit_unit(unit, |u| u.movement = MovementPoints::ONE);
    let rt = SimRuntime::rebuild(w.state());
    let action =
        gp::actions::prepare(crate::World::from_parts(r, w.state(), &rt), A, unit).unwrap();
    let start = w.state().cities().get(city).unwrap().building_eras.len();
    action.apply(w, A);
    let c = w.state().cities().get(city).unwrap();
    let added: Vec<_> = c.building_eras[start..].iter().map(|&(k, _)| k).collect();
    assert_eq!(added, expected);
    assert!(expected.iter().all(|&k| c.has_operating_building(k)));
    if expected[0] == BuildingKind::MedievalWalls {
        assert_eq!((c.outer_hp, c.outer_max_hp), (200, 200));
    }
}

#[test]
#[ignore = "requires GOTM 227 grants_227.py JSON"]
fn gotm_227_newton_and_four_wall_pairs() {
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let records = pair["cities"].as_array().unwrap();
    let mut cities: Vec<_> = records[..5]
        .iter()
        .map(|record| found(&mut w, record))
        .collect();
    w.set_world_era(Era::Medieval);
    for (n, site) in [3344, 3590, 2670, 3262, 3290].into_iter().enumerate() {
        let record = &records[n];
        let city = cities[n];
        w.edit_city(city, |c| {
            c.population = num(&record["population"]["117"]) as u16
        });
        districts::complete(&mut w, city, record, DistrictKind::Campus, site);
        if n < 4 {
            w.add_city_building(city, BuildingKind::Library);
            w.add_city_building(city, BuildingKind::University);
        }
    }
    gp::initialize(&mut w);
    let newton = recruit(&mut w, &pair, 0);
    let james = recruit(&mut w, &pair, 1);
    assert_eq!(w.state().units().get(james).unwrap().charges, 3);
    activate(&mut w, newton, &pair, 4, 3290, 120);
    assert!(w.state().units().get(newton).is_none());
    for record in &records[5..8] {
        cities.push(found(&mut w, record));
    }
    activate(&mut w, james, &pair, 1, 3338, 129);
    assert_eq!(w.state().units().get(james).unwrap().charges, 2);
    let mausoleum = r
        .wonders
        .iter()
        .find(|d| d.key == "halicarnassus_mausoleum")
        .unwrap()
        .kind;
    assert_eq!(records[3]["wonders"][0]["plot"], 2929);
    let count = &report(&pair, &records[3])["WondersConstructed"];
    assert_eq!(count["129"], 0);
    assert_eq!(count["130"], 1);
    let plot = PlotId::new(2929);
    w.transfer_territory(cities[3], plot);
    economy::complete_item(
        &mut w,
        cities[3],
        ProductionItem::Wonder {
            kind: mausoleum,
            plot,
        },
    );
    assert_eq!(w.state().units().get(james).unwrap().charges, 3);
    for (n, site, turn) in [(0, 3427, 131), (5, 3877, 160), (7, 3670, 162)] {
        activate(&mut w, james, &pair, n, site, turn);
    }
    assert!(w.state().units().get(james).is_none());
}

// Recreate the order of sites, independently of the production ledger.
// Complete surviving ordinary districts immediately, since slot ownership
// starts at placement. A failed race releases its internal district.
#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_wonder_loss_and_admiral_ties() {
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let records = pair["cities"].as_array().unwrap();
    let mut cities = Vec::new();
    let oppidum = r
        .leader(Some(Leader::Ambiorix))
        .unwrap()
        .district(DistrictKind::IndustrialZone);
    let slots = pair["district_slots"].as_array().unwrap();
    let counts = &report(&pair, &records[0])["DistrictsConstructed"];
    assert_eq!(
        [&counts["94"], &counts["95"], &counts["98"], &counts["99"]].map(num),
        [4, 5, 5, 4]
    );
    let lost = PlotId::new(num(&pair["lost_wonder_plot"]));
    for (idx, row) in slots.iter().enumerate() {
        if idx == 13 {
            assert!(row.is_null());
            w.set_turn(94);
            w.transfer_territory(cities[0], lost);
            let kind = r
                .wonders
                .iter()
                .find(|d| d.key == "jebel_barkal")
                .unwrap()
                .kind;
            w.place_wonder_site(crate::state::WonderSite {
                city: cities[0],
                kind,
                plot: lost,
                connections: [None; 2],
            });
            continue;
        }
        let site = num(&row[0]);
        let plot = PlotId::new(site);
        let slot = num(&row[1]) as usize;
        if let Some(record) = records.iter().find(|c| c["plot"] == site) {
            cities.push(found(&mut w, record));
        } else if site == 3255 || site == 2929 {
            let (city, key) = if site == 3255 {
                (cities[1], "hanging_gardens")
            } else {
                (cities[3], "halicarnassus_mausoleum")
            };
            let kind = r.wonders.iter().find(|d| d.key == key).unwrap().kind;
            w.transfer_territory(city, plot);
            w.place_wonder_site(crate::state::WonderSite {
                city,
                kind,
                plot,
                connections: [None; 2],
            });
            w.complete_wonder(kind, city, plot);
            continue;
        } else {
            let n = records
                .iter()
                .position(|c| {
                    c["districts"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|d| d["plot"] == site)
                })
                .unwrap();
            let kind = match site {
                2670 | 3590 | 3344 | 3262 | 3290 => DistrictKind::Campus,
                3424 | 3592 => oppidum,
                3508 => DistrictKind::Government,
                2839 => DistrictKind::Aqueduct,
                3013 | 3513 | 3172 => DistrictKind::Harbor,
                _ => panic!("unexpected site {site}"),
            };
            districts::complete(&mut w, cities[n], &records[n], kind, site);
        }
        let d = w.state().board().district(plot).unwrap();
        assert_eq!(
            w.state().players().get(A).unwrap().district_slot(d),
            Some(slot),
            "plot {site}"
        );
        if site == 3287 {
            w.set_turn(98);
            assert!(w.take_wonder_site(lost).is_some());
        }
    }
    let p = w.state().players().get(A).unwrap();
    let order: Vec<_> = p
        .districts_in_slot_order()
        .map(|id| w.state().districts().get(id).unwrap().plot)
        .collect();
    assert_eq!(&order[12..15], &[3013, 3287, 3513].map(PlotId::new));
    gp::initialize(&mut w);
    for index in [2, 4, 6, 10] {
        let t = num(&pair["awards"][index][0]);
        for (&id, record) in cities.iter().zip(records) {
            w.edit_city(id, |c| {
                c.population = num(&record["population"][t.to_string()]) as u16
            });
        }
        let event = pair["gaul_moments"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| {
                m["turn"] == t
                    && m["kind"]
                        .as_str()
                        .unwrap()
                        .starts_with("MOMENT_GREAT_PERSON_CREATED")
            })
            .unwrap();
        let id = recruit(&mut w, &pair, index);
        assert_eq!(
            w.state().units().get(id).unwrap().plot,
            PlotId::new(num(&event["x"]) + 84 * num(&event["y"])),
            "T{t}"
        );
        w.remove_unit(id);
    }
}

// Player Stats stores construction counts separately from all initialized
// units. Supply the production sites, ranks, upgrades and retirement order.
#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_ironclad_before_yi_and_training_peaks() {
    use c6_rules::MilitaryFormation::Single;
    use economy::construction::grant_formation;
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let record = &pair["cities"][0];
    let city = found(&mut w, record);
    districts::complete(&mut w, city, record, DistrictKind::Harbor, 3513);
    let kind = |key: &str| r.units.iter().find(|u| u.key == key).unwrap().kind;
    let count = |s: &GameState, key: &str| s.players().get(A).unwrap().unit_built_count(kind(key));
    let built = &pair["unit_counts"];
    let totals = &pair["totals"]["UnitsTrainedByType"];
    let m = pair["gaul_moments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| {
            m["turn"] == 159
                && m["kind"] == "MOMENT_UNIT_CREATED_FIRST_REQUIRING_STRATEGIC_IN_WORLD"
        })
        .unwrap();
    assert_eq!(m["extra"][0][1], r.unit(kind("ironclad")).collection_index);
    coal::industry(&pair, &mut w, city);
    w.set_turn(159);
    let first = grant_formation(&mut w, city, kind("ironclad"), Single).unwrap();
    w.move_unit(first, PlotId::new(3514));
    assert_eq!(count(w.state(), "ironclad"), 1);
    coal::dispatch(&pair, &mut w, 159);
    gp::initialize(&mut w);
    assert_eq!(pair["awards"][4][1], 0);
    assert_eq!(pair["awards"][4][2], "yi_sun_sin");
    let yi = recruit(&mut w, &pair, 4);
    assert_eq!(w.state().turn(), 160);
    assert_eq!(w.state().units().get(yi).unwrap().plot, PlotId::new(3513));
    w.edit_unit(yi, |u| u.movement = MovementPoints::ONE);
    let rt = SimRuntime::rebuild(w.state());
    let action = gp::actions::prepare(crate::World::from_parts(r, w.state(), &rt), A, yi).unwrap();
    action.apply(&mut w, A);
    assert_eq!(built["IRONCLAD"], count(w.state(), "ironclad"));
    assert_eq!(totals["UNIT_IRONCLAD"], built["IRONCLAD"]);
    assert_eq!(built["GREAT_ADMIRAL"], count(w.state(), "great_admiral"));
    assert_eq!(totals["UNIT_GREAT_ADMIRAL"], 4);

    // The first fleet's unit type is recorded. Supply the two hulls
    // and the issuer. Sweep the delayed slot before the next upkeep.
    use crate::combat::formations;
    let fleet = pair["gaul_moments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["kind"] == "MOMENT_FORMATION_FLEET_FIRST_IN_WORLD")
        .unwrap();
    assert_eq!(fleet["turn"], 160);
    assert_eq!(
        fleet["extra"][0][1],
        r.unit(UnitKind::Ironclad).collection_index
    );
    let second = w
        .state()
        .units()
        .iter()
        .find(|(id, u)| *id != first && u.kind == UnitKind::Ironclad)
        .unwrap()
        .0;
    let unlock = r
        .civics
        .iter()
        .find(|d| d.unlocks_formation == Some(c6_rules::MilitaryFormation::Corps))
        .unwrap();
    w.player_mut(A).unwrap().civics.insert(unlock.kind.index());
    w.edit_unit(first, |u| u.movement = MovementPoints::ONE);
    let merge = formations::prepare(r, w.state(), A, first, second).unwrap();
    let before = w.state().players().get(A).unwrap().ages.era_score;
    assert_eq!(formations::begin_merge(&mut w, merge), Default::default());
    formations::finish_merge(&mut w, merge);
    let owner = w.state().players().get(A).unwrap();
    assert_eq!(fleet["score"], owner.ages.era_score - before);
    let mut pass = owner.unit_turn_end();
    while pass.next_instance(w.state()).is_some() {}
    w.finish_unit_turn(pass);
    for t in 160..=166 {
        w.set_turn(t);
        coal::dispatch(&pair, &mut w, t);
    }

    coal::labs(&pair, &mut w);
    // One possible path to both Field Cannons. Upgrades contribute to the
    // ranged peak but neither one increments the construction counter.
    let ballistics = r.techs.iter().find(|d| d.key == "ballistics").unwrap().kind;
    w.player_mut(A).unwrap().techs.insert(ballistics.index());
    w.player_mut(A).unwrap().set_gold(500_000);
    assert_eq!(totals["UNIT_FIELD_CANNON"], 2);
    for _ in 0..2 {
        let unit = grant_formation(&mut w, city, kind("crossbowman"), Single).unwrap();
        let plan = economy::actions::upgrade_terms(r, w.state(), A, unit).unwrap();
        let id = economy::actions::apply_upgrade(&mut w, A, plan);
        assert_eq!(
            w.state().units().get(id).unwrap().kind,
            kind("field_cannon")
        );
        w.remove_unit(id);
    }
    assert_eq!(built["FIELD_CANNON"], count(w.state(), "field_cannon"));
    for key in ["trebuchet", "modern_armor"] {
        let copies = num(&built[key.to_uppercase()]);
        assert_eq!(totals[format!("UNIT_{}", key.to_uppercase())], copies);
        for _ in 0..copies {
            let unit = grant_formation(&mut w, city, kind(key), Single).unwrap();
            w.remove_unit(unit);
        }
        assert_eq!(u32::from(count(w.state(), key)), copies);
    }
    let p = w.state().players().get(A).unwrap();
    assert_eq!(
        pair["training_peaks"],
        serde_json::json!([
            p.highest_melee_strength,
            p.highest_ranged_strength,
            p.highest_bombard_strength
        ])
    );
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_barkal_race_notices_and_salvage() {
    use crate::state::reports::{WonderNotice, WonderReport};
    let pair = pair();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = crate::SimRuntime::setup();
    log.collect_notices_for(c6_core::PlayerId::new(0));
    let mut w = s.world_mut(&mut log);
    assert_eq!(pair["wonder_race"], serde_json::json!([98, 7, 3188, 3356]));
    let winner = PlayerId::new(7);
    let plot = PlotId::new(3356);
    let lost = PlotId::new(num(&pair["lost_wonder_plot"]));
    let capital = &pair["cities"][0];
    let home = found(&mut w, capital);
    let host = crate::lifecycle::apply_found_city(
        &mut w,
        winner,
        UnitId::NONE,
        PlotId::new(3188),
        String::new(),
    );
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "jebel_barkal")
        .unwrap()
        .kind;
    assert_eq!(pair["seat"]["difficulty"], "DIFFICULTY_DEITY");
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
    assert!(
        pair["gaul_moments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["turn"] == 60
                && row["kind"] == "MOMENT_PLAYER_MET_MAJOR"
                && row["extra"][0][1] == 7)
    );
    w.set_turn(60);
    w.set_met(A, winner);
    let starts = &pair["barkal_starts"];
    let rival = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["plot"] == 3188 && c["owner"] == 7)
        .unwrap();
    assert_eq!(
        starts,
        &serde_json::json!([[72, 7, rival["id"]], [94, 0, capital["id"]]])
    );
    super::actions::contact(&mut w, 0);
    for (n, (owner, city, site)) in [(winner, host, plot), (A, home, lost)]
        .into_iter()
        .enumerate()
    {
        w.set_turn(num(&starts[n][0]));
        if owner == A {
            w.set_world_era(Era::Medieval);
        }
        w.set_active_player(owner);
        w.player_mut(owner)
            .unwrap()
            .techs
            .insert(c6_core::TechKind::IronWorking.index());
        w.transfer_territory(city, site);
        order(&mut w, city, ProductionItem::Wonder { kind, plot: site });
    }
    use crate::state::intelligence::{Gossip, Occurrence};
    let actual: Vec<_> = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|o| {
            let Occurrence::Incident(item) = o else {
                return None;
            };
            matches!(item.kind, Gossip::Wonder(_, k) if k == kind).then_some((
                item.turn,
                item.subject,
                item.kind,
            ))
        })
        .collect();
    assert_eq!(
        actual,
        [
            (72, winner, Gossip::Wonder(host, kind)),
            (94, A, Gossip::Wonder(home, kind))
        ]
    );
    // Supply uninterrupted work at the four reported whole rates.
    w.set_active_player(A);
    for turn in 95..=98 {
        w.set_turn(turn);
        let production = num(&report(&pair, capital)["Production"][turn.to_string()]);
        assert_eq!(
            economy::credit_production(&mut w, home, production as i32 * 100),
            None
        );
    }
    assert_eq!(
        w.state().cities().get(home).unwrap().queue[0].progress,
        14200
    );
    w.set_active_player(winner);
    // The history records contact but not sight at completion.
    for visible in [false, true] {
        let mut branch = w.state().clone();
        let mut context = crate::SimRuntime::setup();
        context.collect_notices_for(c6_core::PlayerId::new(0));
        let mut trial = branch.world_mut(&mut context);
        trial.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot.index());
            if visible {
                p.visible.insert(plot.index());
            }
        });
        assert_eq!(
            economy::credit_production(&mut trial, host, 40000),
            Some(ProductionItem::Wonder { kind, plot })
        );
        assert_eq!(
            trial.state().players().get(A).unwrap().wonders_lost_plots,
            [lost]
        );
        assert_eq!(
            trial.state().cities().get(home).unwrap().production_salvage,
            7100
        );
        assert!(trial.state().board().wonder_site(lost).is_none());
        let mut events = Vec::new();
        events.extend_from_slice(context.notices());
        let notices: Vec<_> = events
            .into_iter()
            .filter_map(|e| match e {
                crate::Notice::WonderNotice(row) => Some(row),
                _ => None,
            })
            .collect();
        assert_eq!(
            notices,
            [
                WonderNotice::Completed {
                    builder: Some(winner),
                    plot: visible.then_some(plot)
                },
                WonderNotice::Failed {
                    city: home,
                    salvage: 71
                }
            ]
            .map(|notice| WonderReport { kind, notice })
        );
    }
}
