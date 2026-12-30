//! Isolate the two independent cities' cumulative identity from growth,
//! combat, reinforcement orders and the unknown earlier loyalty balances.
use super::*;
use crate::WorldMut;
use crate::{
    diplomacy::loyalty::{self, Rebellion},
    lifecycle,
};
use c6_core::BuildingKind;
use c6_core::CityId;

fn site(w: &mut WorldMut<'_>, seat: u32, q: u32) -> CityId {
    lifecycle::apply_found_city(
        w,
        PlayerId::new(seat),
        UnitId::NONE,
        PlotId::new(q),
        String::new(),
    )
}

#[test]
#[ignore = "requires GOTM 228 collections with Free Cities identities"]
fn gotm_228_free_city_identity_ledgers() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let mut state = opening(&d, Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let rows = d["city_entities"].as_array().unwrap();
    let saved = d["independent"].as_array().unwrap();
    assert_eq!(d["survivors_3"], serde_json::json!([907, 1242, 1154]));
    // Use the surviving capitals outside the two radii. 1496 served as
    // the replacement capital after the original at 1247 was captured.
    for (seat, q) in [(1, 3522), (2, 2590), (4, 757), (3, 1496), (3, 907)] {
        site(&mut w, seat, q);
    }
    let targets = saved
        .iter()
        .map(|row| num(&row["plot"]))
        .collect::<Vec<_>>();
    let mut active = Vec::new();
    for turn in 102..=203 {
        w.set_turn(turn);
        for age in d["pressure_ages"].as_array().unwrap() {
            if num(&age[0]).max(102) == turn {
                w.edit_age(PlayerId::new(num(&age[1])), |a| {
                    a.age = match age[2].as_str().unwrap() {
                        "DARK" => Age::Dark,
                        "NORMAL" => Age::Normal,
                        "GOLDEN" => Age::Golden,
                        _ => unreachable!(),
                    }
                });
            }
        }
        // Process the other majors before Free Cities. The following
        // opening supplies today's population. Closing v51 counts agree
        // with opening 203 for every contributing source.
        let sample = (turn + 1).min(203).to_string();
        for row in rows {
            let q = num(&row["plot"]);
            if targets.contains(&q)
                || row["Population"][&sample].is_null()
                || !targets.iter().any(|&t| {
                    w.state()
                        .board()
                        .geometry()
                        .distance(PlotId::new(t), PlotId::new(q))
                        <= 9
                })
            {
                continue;
            }
            let seat = num(&row["owner"]);
            let id = if let Some((id, c)) = w.state().city_at_plot(PlotId::new(q)) {
                if c.owner != PlayerId::new(seat) {
                    assert_eq!((turn, q, seat), (108, 1247, 4));
                    w.transfer_city(id, PlayerId::new(seat));
                }
                id
            } else {
                site(&mut w, seat, q)
            };
            w.edit_city(id, |c| {
                c.population = num(&row["Population"][&sample]) as u16
            });
        }
        if turn == 108 {
            let id = w.state().city_at_plot(PlotId::new(1496)).unwrap().0;
            w.remove_city(id).unwrap();
        }
        for (row, &q) in saved.iter().zip(&targets) {
            let Some(prior) = rows.iter().find(|c| {
                c["plot"] == q
                    && c["Population"][turn.to_string()].is_number()
                    && c["Population"][&sample].is_null()
            }) else {
                continue;
            };
            let seat = num(&prior["owner"]);
            if seat == num(&row["founder"]) && q == 1501 {
                continue;
            }
            assert!(matches!((turn, seat, q), (102, 4, 1501) | (179, 1, 2194)));
            let id = site(&mut w, seat, q);
            w.edit_city(id, |c| {
                c.original_owner = PlayerId::new(num(&row["founder"]));
                c.population = num(&prior["Population"][turn.to_string()]) as u16;
            });
            if row["local"] == 256 {
                w.add_city_building(id, BuildingKind::Monument);
            }
            if row["defenses"] == 400 {
                w.player_mut(PlayerId::new(seat))
                    .unwrap()
                    .techs
                    .insert(r.urban_defenses.unwrap().0.index());
            }
            let free = lifecycle::ownership::rebel(&mut w, id, Rebellion::Free).unwrap();
            assert!(w.state().players().get(free).unwrap().capital.is_none());
            active.push(id);
        }
        for (&id, row) in active.iter().zip(saved) {
            // Only source population affects accumulated totals. Hold
            // the destination at its final size to test the closing rate.
            w.edit_city(id, |c| c.population = num(&row["population"]) as u16);
            loyalty::settle_city_loyalty(&mut w, id);
        }
    }
    assert_eq!(active.len(), 2);
    for (id, row) in active.into_iter().zip(saved) {
        let c = w.state().cities().get(id).unwrap();
        let ledger = c
            .identity
            .accumulated
            .iter()
            .map(|(p, n)| [p.index() as i64, *n])
            .collect::<Vec<_>>();
        assert_eq!(serde_json::json!(ledger), row["ledger"]);
        assert_eq!(
            c.identity.last_change_q8,
            row["rate"].as_i64().unwrap() as i32
        );
        assert_eq!(
            c.identity.inherited_urban_defenses,
            num(&row["defenses"]) as i16
        );
        assert_eq!(c.loyalty_q8(), num(&row["loyalty"]) as i32);
    }
}

#[test]
#[ignore = "requires GOTM 228 collections with Free Cities operation"]
fn gotm_228_empty_assault_is_still_active() {
    use crate::RaidOrder;
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let r = stock_rules();
    let mut state = load_map(&d, "end", Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let saved = &d["independent"];
    let raid = &d["raid"];
    let attacker = num(&saved[0]["attacker"]);
    let start = num(&saved[0]["plot"]);
    // Supply the incident. The first surviving city by player slot
    // is available independently of the operation's target record.
    let first = d["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["owner"] == attacker && c["Population"]["203"].is_number())
        .min_by_key(|c| num(&c["id"]) & 0xffff)
        .unwrap();
    let objective = site(&mut w, attacker, num(&first["plot"]));
    site(&mut w, 1, 3522);
    let home = site(&mut w, attacker, start);
    let free = lifecycle::ownership::rebel(&mut w, home, Rebellion::Free).unwrap();
    let other = site(&mut w, 1, num(&saved[1]["plot"]));
    assert_eq!(
        lifecycle::ownership::rebel(&mut w, other, Rebellion::Free),
        Some(free)
    );
    w.record_aggressor(PlotId::new(start), PlayerId::new(attacker));
    w.set_active_player(free);
    // Exercise both recruitment stages with the control's guards. Their
    // identities, loss dates and the first aggressor's orders are unknown.
    let units = w
        .state()
        .cities()
        .get(home)
        .unwrap()
        .identity
        .independent
        .as_ref()
        .unwrap()
        .roster
        .clone();
    assert_eq!(units.len(), 2);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(
        free,
        Command::Raid(RaidOrder::ReserveFreeCityUnit {
            city: home,
            unit: units[0],
        }),
    )
    .unwrap();
    sim.execute(
        free,
        Command::Raid(RaidOrder::MobilizeFreeCity { city: home, units }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    for id in w.state().players().get(free).unwrap().units.clone() {
        w.remove_unit(id);
    }
    let cannon = r
        .units
        .iter()
        .find(|u| u.key == "field_cannon")
        .unwrap()
        .kind;
    let survivor = crate::world::spawn_unit(
        &mut w,
        free,
        cannon,
        PlotId::new(num(&raid["cannon"])),
        None,
    );
    w.edit_unit(survivor, |u| {
        u.movement = MovementPoints::from_q8(num(&raid["moves"]))
    });
    lifecycle::free_cities::activate(&mut w, free);
    let reloaded: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let city = reloaded.cities().get(home).unwrap();
    let incident = city
        .identity
        .independent
        .as_ref()
        .unwrap()
        .retaliation
        .as_ref()
        .unwrap();
    assert_eq!(incident.city, objective);
    assert_eq!(incident.plot, PlotId::new(num(&raid["target"])));
    assert!(!incident.cancelled);
    assert_eq!(
        incident.members.as_ref().unwrap().len(),
        num(&raid["members"]) as usize
    );
    assert_eq!(reloaded.players().get(free).unwrap().units, vec![survivor]);
    assert!(!lifecycle::free_cities::can_mobilize(
        r,
        &reloaded,
        free,
        home,
        &[survivor]
    ));
}

#[test]
#[ignore = "requires GOTM 228 independent city build queues"]
fn gotm_228_castle_with_inherited_urban_defenses() {
    use crate::state::ProductionItem;
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let row = &d["independent"][1];
    assert_eq!(row["building"], "CASTLE");
    assert_eq!(row["progress"], 40152);
    assert_eq!(row["inherited"], 0);
    let r = stock_rules();
    let mut state = load_map(&d, "end", Leader::BullMoose);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    site(&mut w, 1, 3522);
    let city = site(&mut w, 1, num(&row["plot"]));
    let steel = r.urban_defenses.unwrap().0;
    w.player_mut(PlayerId::new(1))
        .unwrap()
        .techs
        .insert(steel.index());
    let free = lifecycle::ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
    w.set_active_player(free);
    // Restore the prerequisite at the queue check. The original date of
    // construction is unknown. The former owner's Steel is not transferred.
    w.add_city_building(city, BuildingKind::AncientWalls);
    w.player_mut(free)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Castles.index());
    let c = w.state().cities().get(city).unwrap();
    assert!(c.identity.independent.as_ref().unwrap().walls.is_empty());
    assert_eq!(i32::from(c.outer_max_hp), num(&row["defenses"]) as i32);
    let item = ProductionItem::Building(BuildingKind::MedievalWalls);
    let order = Command::City(crate::CityOrder::SetProduction { city, item });
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(free, order).unwrap();
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    assert_eq!(w.state().cities().get(city).unwrap().queue[0].item, item);
    crate::economy::create_building(&mut w, city, BuildingKind::MedievalWalls);
    let c = w.state().cities().get(city).unwrap();
    assert!(c.has_building(BuildingKind::MedievalWalls));
    assert_eq!((c.outer_max_hp, c.outer_hp), (400, 400));
}
