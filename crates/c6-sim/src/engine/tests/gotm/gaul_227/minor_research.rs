use super::*;
use crate::{progression, world::barbarians};
use c6_state::income::TICK;

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_nonmajor_research_and_unused_envoys() {
    let pair = pair();
    let accounts = pair["research_accounts"].as_array().unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_world_era(Era::Modern);
    w.edit_archaeology(|a| {
        a.land_generated = true;
        a.sea_generated = true;
    });
    let barb = PlayerId::new(21);
    let tech = |key: &str| {
        let name = key.strip_prefix("TECH_").unwrap().to_ascii_lowercase();
        let key = if name == "the_wheel" { "wheel" } else { &name };
        r.techs.iter().find(|d| d.key == key).unwrap().kind
    };
    let civic = |key: &str| {
        let name = key.strip_prefix("CIVIC_").unwrap().to_ascii_lowercase();
        let key = match name.as_str() {
            "games_recreation" => "games_and_recreation",
            "drama_poetry" => "drama_and_poetry",
            k => k,
        };
        r.civics.iter().find(|d| d.key == key).unwrap().kind
    };
    let thresholds = [
        ("techs", "TECH_ELECTRICITY"),
        ("techs", "TECH_RADIO"),
        ("techs", "TECH_CHEMISTRY"),
        ("civics", "CIVIC_TOTALITARIANISM"),
        ("civics", "CIVIC_COLD_WAR"),
    ];
    let hold = |seat: usize, tree: &str, key: &str| {
        thresholds.contains(&(tree, key)) && accounts[..seat].iter().all(|r| r[tree][key].is_null())
    };
    // Supply closing ownership. Only the granting civics need completion
    // callbacks here. No private discovery order is implied.
    for (seat, row) in accounts.iter().enumerate() {
        let id = PlayerId::new(seat as u32);
        if seat == 20 {
            // The attachment serializes Free Cities before Barbarians.
            // Use the same initializer as stock setup before loading any
            // closing discoveries. Both queues in 786068 have length zero.
            assert_eq!(
                crate::lifecycle::ownership::free_player(r, &mut w),
                Some(id)
            );
            let p = w.state().players().get(id).unwrap();
            assert!(p.cities.is_empty() && p.units.is_empty());
            assert!(p.current_tech.is_none() && p.current_civic.is_none());
            assert_eq!(
                p.discovered.iter_ones().count(),
                w.state().board().plot_count()
            );
            for (other, player) in w.state().players().iter() {
                assert_eq!(
                    w.state().diplomacy().at_war(id, other),
                    player.kind == PlayerKind::Major
                );
            }
        } else if seat >= 8 {
            let kind = match seat {
                21 => PlayerKind::Barbarian,
                _ => PlayerKind::CityState,
            };
            assert_eq!(
                id,
                w.add_player(Player::new(
                    PlayerId::NONE,
                    String::new(),
                    kind,
                    w.state().board().plot_count(),
                    r.techs.len(),
                    r.civics.len(),
                    r.units.len(),
                    r.resources.len(),
                    i.chiefdom,
                ))
            );
        }
        if id == barb {
            for (key, value) in row["tech_progress_q8"].as_object().unwrap() {
                w.player_mut(id)
                    .unwrap()
                    .set_tech_progress_precise(tech(key).index(), i64::from(num(value)) * TICK);
            }
            continue;
        }
        for key in row["techs"].as_object().unwrap().keys() {
            if !hold(seat, "techs", key) {
                w.player_mut(id).unwrap().insert_tech(tech(key));
            }
        }
        for key in row["civics"].as_object().unwrap().keys() {
            if hold(seat, "civics", key) {
                continue;
            }
            let d = r.civic(civic(key));
            if seat >= 8 && (d.envoy_grant > 0 || d.trade_routes > 0) {
                progression::grant_civic(r, &mut w, id, d.kind);
            } else {
                w.player_mut(id).unwrap().insert_civic(d.kind);
            }
        }
    }

    // These five discoveries have exactly four owners among eight majors.
    // Reissue one owner's completion against the other three in the Modern era.
    let mut copied = 0;
    for (tree, key) in thresholds {
        let owners: Vec<_> = (0..8)
            .filter(|&seat: &usize| accounts[seat][tree][key] == 1)
            .collect();
        assert_eq!(owners.len(), 4);
        let actor = PlayerId::new(owners[0] as u32);
        if tree == "techs" {
            progression::grant_technology(r, &mut w, actor, tech(key));
        } else {
            progression::grant_civic(r, &mut w, actor, civic(key));
        }
        for (seat, row) in accounts.iter().enumerate().take(20).skip(8) {
            if row[tree][key] == 1 {
                continue;
            }
            let p = w.state().players().get(PlayerId::new(seat as u32)).unwrap();
            let (balance, saved) = if tree == "techs" {
                (
                    p.tech_progress_precise(tech(key).index()),
                    &row["tech_progress_q8"][key],
                )
            } else {
                (
                    p.civic_progress_precise(civic(key).index()),
                    &row["civic_progress_q8"][key],
                )
            };
            assert_eq!(balance, i64::from(num(saved)) * TICK, "{seat} {key}");
            copied += 1;
        }
    }
    assert_eq!(copied, 33);
    let mut rt = SimRuntime::rebuild(&s);
    for _ in 0..2 {
        log.clear();
        barbarians::activate_research(r, &mut s.world_mut(&mut log), barb);
        rt.sync_spatial(r, &s, &mut log);
        rt.verify_matches_rebuild(&s).unwrap();
        let p = s.players().get(barb).unwrap();
        assert_eq!((p.techs.count(), p.civics.count()), (50, 33));
        let row = &accounts[21];
        assert_eq!(row["tech_queue"], serde_json::json!(["TECH_ROCKETRY"]));
        let selected = tech(row["tech_queue"][0].as_str().unwrap());
        assert!(
            s.technology_node(r.tech(selected))
                .available(p.techs, false)
        );
        assert!(row["civic_queue"].as_array().unwrap().is_empty());
        assert!(row["eurekas"].as_object().unwrap().is_empty());
        assert!(row["inspirations"].as_object().unwrap().is_empty());
        assert_eq!(num(&row["tech_overflow_q8"]), 0);
        assert_eq!(num(&row["civic_overflow_q8"]), 303 * 256);
        assert_eq!(row["tech_progress_q8"].as_object().unwrap().len(), 4);
        for k in row["techs"].as_object().unwrap().keys() {
            assert!(p.has_tech(tech(k)));
        }
        for k in row["civics"].as_object().unwrap().keys() {
            assert!(p.has_civic(civic(k)));
        }
        for (key, value) in row["tech_progress_q8"].as_object().unwrap() {
            assert_eq!(
                p.tech_progress_precise(tech(key).index()),
                i64::from(num(value)) * TICK
            );
        }
        for seat in 8..22usize {
            let p = s.players().get(PlayerId::new(seat as u32)).unwrap();
            assert_eq!(
                u32::from(p.envoys_available),
                num(&pair["unused_envoys"][seat]),
                "{seat}"
            );
            assert_eq!((p.trade_capacity, p.governor_titles), (1, 0));
        }
    }

    // Each serial is one period of independence, including three at
    // the same center. The era messages are dated, the votes are not.
    assert_eq!(
        pair["independent_cities"],
        serde_json::json!([
            [2308, 0, 4, 0],
            [2308, 0, 4, 0],
            [2675, 0, 4, 0],
            [1958, 0, 4, 0],
            [2308, 0, 4, 0],
            [2181, 1, 0, 400]
        ])
    );
    assert_eq!(
        pair["independent_eras"],
        serde_json::json!([
            [108, "ERA_ANCIENT", "ERA_CLASSICAL"],
            [116, "ERA_CLASSICAL", "ERA_MEDIEVAL"],
            [177, "ERA_MEDIEVAL", "ERA_RENAISSANCE"],
            [185, "ERA_RENAISSANCE", "ERA_INDUSTRIAL"]
        ])
    );
    let free = PlayerId::new(20);
    let row = &accounts[20];
    let rigging = tech("TECH_SQUARE_RIGGING");
    let naval = civic("CIVIC_NAVAL_TRADITION");
    assert_eq!(
        row["tech_queue"],
        serde_json::json!(["TECH_SQUARE_RIGGING"])
    );
    assert_eq!(
        row["civic_queue"],
        serde_json::json!(["CIVIC_NAVAL_TRADITION", "CIVIC_NAVAL_TRADITION"])
    );
    // Isolate the saved queues at zero city income, as between tenures.
    // This is a branch, since the final city is still independent.
    let mut w = s.world_mut(&mut log);
    let mut p = w.player_mut(free).unwrap();
    p.clear_research_reports();
    p.set_era(Era::Industrial);
    p.set_current_tech(Some(rigging));
    p.set_civic_queue(&[naval, naval]);
    p.set_science_overflow_precise(i64::from(num(&row["tech_overflow_q8"])) * TICK);
    p.set_tech_progress_precise(
        rigging.index(),
        i64::from(num(&row["tech_progress_q8"]["TECH_SQUARE_RIGGING"])) * TICK,
    );
    p.set_civic_progress_precise(
        naval.index(),
        i64::from(num(&row["civic_progress_q8"]["CIVIC_NAVAL_TRADITION"])) * TICK,
    );
    drop(p);
    let previous = PlayerId::new(19);
    w.set_active_player(previous);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    sim.advance_roster(previous, &mut Vec::new());
    let s = sim.state();
    assert_eq!(s.active_player(), free);
    let p = s.players().get(free).unwrap();
    assert!(p.has_tech(rigging) && p.current_tech.is_none());
    assert_eq!(p.research_reports.len(), 1);
    assert_eq!(p.science_overflow_precise(), 215212 * TICK);
    assert!(p.civic_queue().eq([naval, naval]));
    assert_eq!(p.civic_progress_precise(naval.index()), 38508 * TICK);
    sim.runtime().verify_matches_rebuild(s).unwrap();
}
