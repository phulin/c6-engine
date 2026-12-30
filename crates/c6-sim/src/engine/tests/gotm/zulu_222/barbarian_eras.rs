//! Target era in archaeological records is the defender's personal era.
use super::*;
use crate::{progression::archaeology, world::barbarians};
use c6_rules::Era;
use c6_state::archaeology::Source;

#[test]
#[ignore = "requires the GOTM 222 pair and moments"]
fn gotm_222_barbarian_battle_eras() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let mut s = opening(&pair, Leader::Shaka);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let barb = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    assert_eq!(barb.index(), 6);
    let mut counts = [0; 6];
    let mut zulu = 0;
    let mut rows = moments.as_array().unwrap().iter().peekable();
    for turn in 1..=211 {
        w.set_turn(turn);
        // Supply combat locations and the attackers' reported eras.
        // All six majors play before seat 63.
        while let Some(m) = rows.next_if(|m| m["turn"] == turn) {
            let water = m["kind"] == "MOMENT_SHIP_SUNK";
            if !water && m["kind"] != "MOMENT_BATTLE_FOUGHT" {
                continue;
            }
            let data = |key: u32| {
                num(&m["extra"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|x| x[0] == key)
                    .unwrap()[1])
            };
            if data(2801681860) != 63 {
                continue;
            }
            let actor = PlayerId::new(num(&m["seat"]));
            let plot = PlotId::new(num(&m["x"]) + 74 * num(&m["y"]));
            let era = r
                .techs
                .iter()
                .find(|d| d.era as u32 == data(1306798379))
                .unwrap()
                .era;
            w.player_mut(actor).unwrap().set_era(era);
            archaeology::battle(&mut w, actor, barb, plot, water);
            let record = w.state().archaeology().moments.last().unwrap();
            assert_eq!(record.source == Source::Shipwreck, water);
            let (id, target) = record.opponent.unwrap();
            assert_eq!(id, barb);
            assert_eq!(target as u32, data(1453187739), "T{turn}");
            counts[target as usize] += 1;
            if actor.index() == 0 {
                zulu += 1;
            }
        }
        // At each transition supply three of six majors with a common
        // discovery. Neither its identity nor its actual providers are known.
        let next = match turn {
            71 => Some(Era::Medieval),
            105 => Some(Era::Renaissance),
            130 => Some(Era::Industrial),
            170 => Some(Era::Modern),
            _ => None,
        };
        if let Some(era) = next {
            for seat in 1..=3 {
                let mut p = w.player_mut(PlayerId::new(seat)).unwrap();
                if era == Era::Medieval {
                    p.insert_civic(r.civics.iter().find(|d| d.era == era).unwrap().kind);
                } else {
                    p.insert_tech(r.techs.iter().find(|d| d.era == era).unwrap().kind);
                }
            }
        }
        barbarians::activate_research(r, &mut w, barb);
        if turn == 1 {
            let p = w.state().players().get(barb).unwrap();
            assert!(p.has_tech(i.shipbuilding));
            assert_eq!(p.era, Era::Ancient);
        }
    }
    assert_eq!(counts, [0, 103, 112, 74, 103, 120]);
    assert_eq!(zulu, 85);
}

#[test]
#[ignore = "requires the GOTM 222 pair, moments and clans"]
fn gotm_222_clan_dispersals_after_theft() {
    use c6_rules::barbarians::{ClanKind, TribeKind, TribeName};
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let moments = read("C6_GOTM_222_MOMENTS");
    let clans = read("C6_GOTM_222_CLANS");
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut count = 0;
    for m in moments.as_array().unwrap().iter().filter(|m| {
        m["seat"] == 0
            && matches!(
                m["kind"].as_str(),
                Some(
                    "MOMENT_BARBARIAN_CAMP_DESTROYED"
                        | "MOMENT_BARBARIAN_CAMP_DESTROYED_NEAR_YOUR_CITY"
                )
            )
    }) {
        let turn = num(&m["turn"]);
        let site = PlotId::new(num(&m["x"]) + num(&pair["start"]["width"]) * num(&m["y"]));
        let mut s = opening(&pair, Leader::Shaka);
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_clan_claim_counter(0);
        w.player_mut(actor)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Deity));
        for c in pair["cities"]
            .as_array()
            .unwrap()
            .iter()
            .take_while(|c| c["founded"].as_u64().is_some_and(|t| t <= u64::from(turn)))
        {
            w.set_turn(num(&c["founded"]));
            crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                actor,
                UnitId::NONE,
                PlotId::new(num(&c["plot"])),
                String::new(),
            );
        }
        w.set_turn(turn);
        let (index, kind, number) = match turn {
            48 => (17, ClanKind::Forest, 3),
            74 => (0, ClanKind::Hills, 6),
            _ => unreachable!(),
        };
        let record = &clans[1][index];
        assert_eq!(record["x"], m["x"]);
        assert_eq!(record["y"], m["y"]);
        assert_eq!(record["alive"], 0);
        let order: Vec<_> = record["stolen"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| {
                r.techs
                    .iter()
                    .find(|t| n == t.collection_index)
                    .unwrap()
                    .kind
            })
            .collect();
        w.set_world_era(Era::Classical);
        w.place_camp(site, turn);
        let tribe = w
            .start_tribe(
                site,
                TribeName {
                    kind: TribeKind::Clan(kind),
                    number,
                },
            )
            .unwrap();
        w.edit_tribe(tribe, |t| {
            t.theft_order = order.clone();
            let clan = t.clan.as_mut().unwrap();
            clan.steal_cooldown = num(&record["cooldown"]) as i32;
            for tech in &order {
                clan.stolen.insert(tech.index());
            }
        });
        // Masonry and Currency finish on T50 and T63. The score admits
        // either prior Eureka on T48. Exercise both without dating either.
        let cases = if turn == 48 {
            assert_eq!(order, [i.masonry, i.currency]);
            vec![
                (Some(i.masonry), i.currency, 4700),
                (Some(i.currency), i.masonry, 2500),
            ]
        } else {
            assert_eq!(
                order,
                [i.astrology, i.masonry, i.currency, i.apprenticeship]
            );
            for &k in &order[..3] {
                w.player_mut(actor).unwrap().insert_tech(k);
            }
            vec![(None, i.apprenticeship, 14300)]
        };
        for (prior, tech, science) in cases {
            let mut branch = s.clone();
            let mut w = branch.world_mut(&mut log);
            if let Some(k) = prior {
                w.player_mut(actor)
                    .unwrap()
                    .trigger_boost(c6_rules::boosts::Reward::Eureka(k));
            }
            w.edit_age(actor, |a| {
                a.age = Age::Normal;
                a.dedications.insert(Dedication::FreeInquiry as usize);
            });
            let unit = crate::world::spawn_unit(r, &mut w, actor, i.warrior, site, None);
            assert!(w.state().board().has_camp(site));
            let before = w.state().players().get(actor).unwrap().ages.era_score;
            let mut sim = Simulator::from_snapshot(branch).with_runtime_verification(true);
            let report = sim
                .execute(actor, Command::Combat(CombatOrder::DisperseClan { unit }))
                .unwrap();
            let guard = sim.state().units().get(unit).unwrap();
            assert!(guard.has_moved && guard.movement.is_zero() && !guard.acted_this_turn);
            let cleared = GameEvent::CampCleared {
                player: actor,
                plot: site,
            };
            assert_eq!(report.events.iter().filter(|e| **e == cleared).count(), 1);
            let retired = &sim.state().tribes()[tribe.index()];
            assert!(!retired.alive && !sim.state().board().has_camp(site));
            assert_eq!(retired.rampage_target, Some(actor));
            assert_eq!(retired.theft_order, order);
            assert_eq!(
                retired.clan.unwrap().steal_cooldown,
                record["cooldown"].as_i64().unwrap() as i32
            );
            let player = sim.state().players().get(actor).unwrap();
            for &k in &order {
                assert_eq!(
                    player.tech_progress[k.index()],
                    if k == tech { science } else { 0 }
                );
                assert_eq!(
                    player.tech_boosts.contains(k.index()),
                    k == tech || Some(k) == prior
                );
            }
            let ages = &player.ages;
            let credit = ages.quest_scores.points(EraQuest::Eureka);
            assert_eq!(credit, 1);
            let graph = |n: usize| pair["graphs"]["ERASCORE"][n - 1][1].as_f64().unwrap() as u32;
            assert_eq!(
                ages.era_score - before,
                graph(turn as usize + 1) - graph(turn as usize)
            );
            assert_eq!(ages.era_score - before - credit, num(&m["score"]));
        }
        assert_eq!(
            pair["turns"][turn as usize - 1]["stats"]["BarbarianCampsCleared"],
            count
        );
        count += 1;
        assert_eq!(
            pair["turns"][turn as usize]["stats"]["BarbarianCampsCleared"],
            count
        );
    }
    assert_eq!(count, 2);
}

#[test]
#[ignore = "requires the GOTM 222 pair and clan ledgers"]
fn gotm_222_clan_bribe() {
    use c6_rules::barbarians::{ClanDeal, ClanKind, TribeKind, TribeName};
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ledger = read("C6_GOTM_222_CLANS");
    assert_eq!(ledger[0].as_array().unwrap().len(), 0);
    let tribes = ledger[1].as_array().unwrap();
    assert_eq!(tribes.len(), 27);
    assert_eq!(
        tribes
            .iter()
            .flat_map(|t| t["bribes"].as_array().unwrap())
            .map(|b| num(&b["count"]))
            .sum::<u32>(),
        12
    );
    let local = num(&pair["seat"]["local_player"]);
    let paid: Vec<_> = tribes
        .iter()
        .flat_map(|t| t["bribes"].as_array().unwrap().iter().map(move |b| (t, b)))
        .filter(|(_, b)| b["seat"] == local)
        .collect();
    assert_eq!(paid.len(), 1);
    let (tribe, bribe) = paid[0];
    assert_eq!(tribe["name"], "BARBARIAN_CLAN_MELEE_HILLS_5");
    assert_eq!(bribe["count"], 1);
    let turn = num(&bribe["last"]);
    assert_eq!(turn, 181);
    let camp = PlotId::new(num(&tribe["x"]) + num(&pair["start"]["width"]) * num(&tribe["y"]));
    let actor = PlayerId::new(local as _);
    let mut state = opening(&pair, Leader::Shaka);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let sample = &pair["turns"][turn as usize - 1];
    // Recreate the city count at the recorded sites. The four acquired
    // cities need no previous owners for this price calculation.
    for c in pair["cities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| num(&c["appeared"]) < turn)
    {
        w.set_turn(num(&c["appeared"]));
        crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            String::new(),
        );
    }
    assert_eq!(
        w.state().players().get(actor).unwrap().cities.len(),
        num(&sample["cities"]) as usize
    );
    w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.set_turn(turn);
    w.set_clan_claim_counter(0);
    w.place_camp(camp, turn);
    let id = w
        .start_tribe(
            camp,
            TribeName {
                kind: TribeKind::Clan(ClanKind::Hills),
                number: 5,
            },
        )
        .unwrap();
    w.update_player_sight(actor, |p, _, _| {
        p.discovered.insert(camp.index());
        p.visible.insert(camp.index());
    });
    use c6_state::income::TICK;
    let ticks = |n: usize| (pair["graphs"]["TOTALGOLD"][n][1].as_f64().unwrap() * 256.) as i64;
    let balance = ticks(turn as usize - 1);
    let next = ticks(turn as usize);
    assert_eq!(balance / 256, i64::from(num(&sample["stats"]["Gold"])));
    assert_eq!(bribe["gold_ticks"], serde_json::json!([balance, next]));
    w.set_treasury_precise(actor, balance * TICK, 0);
    let cmd = Command::Combat(CombatOrder::ClanDeal {
        camp,
        deal: ClanDeal::Bribe,
    });
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(actor, cmd.clone()).unwrap();
    let t = &sim.state().tribes()[id.index()];
    assert_eq!(t.transactions[0].turn, turn);
    assert_eq!(t.protection(actor), 20);
    let remaining = sim.state().players().get(actor).unwrap().gold_precise();
    assert_eq!(remaining, (balance - 550 * 256) * TICK);
    assert_eq!(next * TICK - remaining, -64080 * TICK);
    assert!(sim.validate(actor, &cmd).is_err());
}

#[test]
#[ignore = "requires GOTM 222 pair, clan ledgers and moments"]
fn gotm_222_clan_bribes_after_retirement() {
    use c6_rules::barbarians::{ClanDeal, ClanKind, TribeKind, TribeName};
    use c6_state::income::TICK;
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ledger = read("C6_GOTM_222_CLANS");
    let moments = read("C6_GOTM_222_MOMENTS");
    let (r, i) = stock_rules();
    // Each branch isolates one last payment. Supply the payer's sampled
    // city count before any same-turn foundation or conquest.
    let mut count = 0;
    for (index, kind, number, retired) in [
        (4, ClanKind::Open, 6, 21),
        (14, ClanKind::Forest, 4, 38),
        (20, ClanKind::Open, 4, 129),
    ] {
        let record = &ledger[1][index];
        let camp =
            PlotId::new(num(&record["x"]) + num(&pair["start"]["width"]) * num(&record["y"]));
        if index == 20 {
            assert_eq!(ledger[2]["17"], serde_json::json!([retired]));
            let p = &pair["end"]["plots"][camp.index()];
            assert_eq!(p["saved_owner"], 17);
            assert_eq!(p["placed"], true);
        } else {
            assert!(moments.as_array().unwrap().iter().any(|m| {
                m["kind"]
                    .as_str()
                    .unwrap()
                    .starts_with("MOMENT_BARBARIAN_CAMP_DESTROYED")
                    && m["turn"] == retired
                    && m["x"] == record["x"]
                    && m["y"] == record["y"]
            }));
        }
        for payment in record["bribes"].as_array().unwrap() {
            let actor = PlayerId::new(num(&payment["seat"]));
            let turn = num(&payment["last"]);
            assert!(turn > retired);
            assert_eq!(payment["left"], 20);
            let mut state = opening(&pair, Leader::Shaka);
            let mut log = DeltaLog::new();
            let mut w = state.world_mut(&mut log);
            let player = |kind| {
                Player::new(
                    PlayerId::NONE,
                    String::new(),
                    kind,
                    pair["start"]["plots"].as_array().unwrap().len(),
                    r.techs.len(),
                    r.civics.len(),
                    r.units.len(),
                    r.resources.len(),
                    i.chiefdom,
                )
            };
            w.add_player(player(PlayerKind::Barbarian));
            w.set_clan_claim_counter(0);
            w.set_turn(retired);
            w.place_camp(camp, retired);
            let id = w
                .start_tribe(
                    camp,
                    TribeName {
                        kind: TribeKind::Clan(kind),
                        number,
                    },
                )
                .unwrap();
            assert!(w.remove_camp(r, camp));
            if index == 20 {
                let minor = w.add_player(player(PlayerKind::CityState));
                crate::lifecycle::create_city(r, i, &mut w, minor, None, camp, String::new());
            }
            w.set_turn(turn);
            for c in pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| {
                    c["owner"] == payment["seat"] && c["Population"][turn.to_string()].is_number()
                })
            {
                crate::lifecycle::apply_found_city(
                    r,
                    i,
                    &mut w,
                    actor,
                    UnitId::NONE,
                    PlotId::new(num(&c["plot"])),
                    String::new(),
                );
            }
            let price = match index {
                4 => 200,
                14 => 250,
                _ => 550,
            };
            // Some snapshots precede sufficient funds. Supply the shortfall
            // without attributing it to a particular payment or income item.
            let initial = payment["gold_ticks"][0].as_i64().unwrap().max(price * 256);
            w.set_treasury_precise(actor, initial * TICK, 0);
            w.set_active_player(actor);
            let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
            let cmd = Command::Combat(CombatOrder::ClanDeal {
                camp,
                deal: ClanDeal::Bribe,
            });
            sim.execute(actor, cmd.clone()).unwrap();
            let tribe = &sim.state().tribes()[id.index()];
            assert!(!tribe.alive);
            assert_eq!(tribe.transactions[0].turn, turn);
            if index == 20 {
                assert_eq!(tribe.clan.unwrap().conversion_points, -1);
                assert_eq!(record["conversion"], -1);
            }
            assert_eq!(tribe.protection(actor), num(&payment["left"]));
            assert_eq!(
                sim.state().players().get(actor).unwrap().gold_precise(),
                (initial - price * 256) * TICK
            );
            assert!(sim.validate(actor, &cmd).is_err());
            count += 1;
        }
    }
    assert_eq!(count, 4);
}

#[test]
#[ignore = "requires GOTM 222 pair and clan ledger"]
fn gotm_222_clan_replacement_sight() {
    use c6_rules::barbarians::{ClanKind, TribeKind, TribeName};
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ledger = read("C6_GOTM_222_CLANS");
    let records = ledger[1].as_array().unwrap();
    let weights = records
        .iter()
        .flat_map(|row| row["targets"].as_array().unwrap());
    assert_eq!(weights.clone().count(), 97);
    assert_eq!(weights.map(|v| num(&v[1])).sum::<u32>(), 2651);
    let old = &records[24];
    let new = &records[25];
    assert_eq!(
        old["targets"],
        serde_json::json!([[5, 207], [0, 120], [3, 96]])
    );
    assert_eq!(new["targets"], serde_json::json!([[0, 25], [5, 4]]));
    assert_eq!((&old["x"], &old["y"]), (&new["x"], &new["y"]));
    let camp = PlotId::new(num(&old["x"]) + num(&pair["start"]["width"]) * num(&old["y"]));
    let mut state = opening(&pair, Leader::Shaka);
    let (r, i) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let barb = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Barbarian,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let actor = PlayerId::new(0);
    let other = PlayerId::new(5);
    w.set_clan_claim_counter(0);
    w.place_camp(camp, 1);
    let first = w
        .start_tribe(
            camp,
            TribeName {
                kind: TribeKind::Clan(ClanKind::Hills),
                number: 5,
            },
        )
        .unwrap();
    w.remove_camp(r, camp);
    w.place_camp(camp, 2);
    let second = w
        .start_tribe(
            camp,
            TribeName {
                kind: TribeKind::Clan(ClanKind::Open),
                number: 2,
            },
        )
        .unwrap();
    // Controlled placements, not inferred orders. A new clan's roster
    // must be able to gain weight independently of the original tribe.
    let target = PlotId::new(1464);
    let hidden = crate::world::spawn_unit(r, &mut w, actor, i.scout, target, None);
    let camo = r
        .promotions
        .iter()
        .find(|p| p.key == "camouflage")
        .unwrap()
        .kind;
    w.edit_unit(hidden, |u| {
        u.promotions.insert(camo.index());
    });
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let guard = crate::world::spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        barb,
        i.warrior,
        camp,
        Some(second),
    );
    sim.publish_sight();
    let s = sim.state();
    let viewer = s.players().get(barb).unwrap();
    assert!(viewer.visible.contains(target.index()));
    assert!(!visibility::sees_unit(
        r,
        s,
        viewer,
        s.units().get(hidden).unwrap()
    ));
    assert_eq!(s.tribes()[second.index()].incite_targets, [(actor, 1)]);
    assert!(s.tribes()[first.index()].incite_targets.is_empty());
    // Another unit entering that visible plot is not a ViewUnit from
    // this camp. Entering an adjacent plot credits only the old record.
    let trader = crate::world::spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        other,
        i.trader,
        target,
        None,
    );
    sim.publish_sight();
    assert_eq!(
        sim.state().tribes()[second.index()].incite_targets,
        [(actor, 1)]
    );
    sim.state
        .world_mut(&mut sim.deltas)
        .move_unit(trader, PlotId::new(1463));
    sim.publish_sight();
    assert_eq!(
        sim.state().tribes()[first.index()].incite_targets,
        [(other, 1)]
    );
    // The camp hill cuts off the Trader as well as the more distant
    // Scout. Returning to the hill reacquires both in one batch.
    assert!(sim.state().board().is_hills(camp));
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.move_unit(guard, PlotId::new(1461));
    w.move_unit(guard, camp);
    sim.publish_sight();
    assert_eq!(
        sim.state().tribes()[second.index()].incite_targets,
        [(actor, 2), (other, 1)]
    );

    // Repeat this visibility transition across the actual ownership
    // replacement path. The source is gone when publication runs.
    use crate::movement::ownership::{self, Source as Transfer};
    let mut cold = Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        w.move_unit(guard, PlotId::new(1461));
        w.move_unit(guard, camp);
        // The foreign arrival precedes removal. The Trader leaves sight
        // before conversion and the replacement unit arrives afterwards.
        w.move_unit(trader, target);
        w.move_unit(trader, PlotId::new(1463));
        w.remove_unit(trader);
        w.remove_camp(r, camp);
        let new_guard = ownership::change(r, &mut w, guard, actor, Transfer::Clan).unwrap();
        assert!(w.state().units().get(guard).is_none());
        assert!(w.state().units().get(new_guard).unwrap().tribe.is_none());
        game.runtime
            .sync_spatial(&game.rules, &game.state, &mut game.deltas);
        game.publish_sight();
        game.runtime
            .sync_spatial(&game.rules, &game.state, &mut game.deltas);
        game.runtime.verify_matches_rebuild(game.state()).unwrap();
        assert_eq!(
            game.state().tribes()[first.index()].incite_targets,
            [(other, 2)]
        );
        let p = game.state().players().get(other).unwrap();
        assert!(!p.visible.contains(camp.index()));
        assert!(p.remembered[camp.index()].has_camp());
        assert!(!game.state().players().get(actor).unwrap().remembered[camp.index()].has_camp());
        assert_eq!(
            game.state().tribes()[second.index()].incite_targets,
            [(actor, 3), (other, 2)]
        );
    }
    assert_eq!(sim.state(), cold.state());
}
