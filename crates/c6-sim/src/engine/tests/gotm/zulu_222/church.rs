//! The occurrence identifies both types, with no coordinates or payout.
use super::*;
use crate::progression::culture::improvement_tourism_source;
use c6_core::CivicKind;
use c6_rules::{Civilization, PlunderKind};

#[test]
fn rock_hewn_church_is_foreign_to_shaka() {
    let r = stock_rules();
    let def = r
        .improvements
        .iter()
        .find(|d| d.key == "rock_hewn_church")
        .unwrap();
    assert_eq!(def.civilization, Some(Civilization::Ethiopia));
    assert_eq!(def.prereq_civic, Some(CivicKind::DramaAndPoetry));
    assert!(def.disaster_resistant && def.excludes_adjacent_copy && def.requires_hills);
    assert!(def.valid_features.contains(&(Feature::VolcanicSoil, None)));
    assert_eq!(
        (def.appeal, def.faith_tourism_tech),
        (1, Some(c6_core::TechKind::Flight))
    );
    assert_eq!((def.plunder, def.plunder_amount), (PlunderKind::Faith, 25));
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 8, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        80,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        c6_core::GovernmentKind::Chiefdom,
    ));
    w.player_mut(actor).unwrap().leader = Some(Leader::Shaka);
    w.player_mut(actor)
        .unwrap()
        .civics
        .insert(CivicKind::DramaAndPoetry.index());
    crate::lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, PlotId::new(44), String::new());
    let plot = PlotId::new(45);
    w.set_terrain(plot, Terrain::Grassland, true);
    assert_eq!(
        economy::construction::improvement_site(r, w.state(), actor, plot, def.kind),
        Err("improvement unavailable to this civilization")
    );
}

#[test]
#[ignore = "requires GOTM 222 pair and ratings with gossip occurrences"]
fn gotm_222_cavalry_pillages_rock_hewn_church() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let data = read("C6_GOTM_222_RATINGS");
    let raids = data["actions"]["pillages"].as_array().unwrap();
    let raid = raids.iter().find(|v| v["turn"] == 201).unwrap();
    assert_eq!(raid["unit"], "cavalry");
    assert_eq!(raid["improvement"], "rock_hewn_church");
    let r = stock_rules();
    let church = r
        .improvements
        .iter()
        .find(|d| raid["improvement"] == d.key)
        .unwrap()
        .kind;
    let cavalry = r.units.iter().find(|d| raid["unit"] == d.key).unwrap().kind;
    let actor = PlayerId::new(0);
    let rival = PlayerId::new(4);
    let mut state = load_map(&pair, "end", Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(201);
    w.set_met(actor, rival);
    w.set_war(actor, rival, true);
    // Only the progress counts enter plunder. The exact research order,
    // any policy multiplier and the target site are unknown.
    let stats = &pair["turns"][200]["stats"];
    let p = w.player_mut(actor).unwrap();
    for tech in r.techs.iter().take(num(&stats["TechsAcquired"]) as usize) {
        p.techs.insert(tech.kind.index());
    }
    for civic in r.civics.iter().take(num(&stats["CivicsAcquired"]) as usize) {
        p.civics.insert(civic.kind.index());
    }
    let progress = economy::actions::progress_percent(r, w.state(), actor);
    assert_eq!(progress, 4800 / r.techs.len() as i64);
    let amount = 25 + 225 * progress / 100;
    eprintln!("T201 {progress}% progress, {amount} Faith before modifiers");
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        rival,
        UnitId::NONE,
        PlotId::new(2155),
        String::new(),
    );
    for (n, faith) in [(2082, 7), (2157, 7), (2377, 4)] {
        let tile = &pair["end"]["plots"][n];
        assert_eq!(tile["saved_owner"], 4);
        assert_eq!(tile["im"], "IMPROVEMENT_ROCK_HEWN_CHURCH");
        let plot = PlotId::new(n as u32);
        w.claim_plot_for_city(city, plot);
        w.set_improvement(plot, church);
        assert_eq!(
            economy::plot_yields(r, w.state(), plot, Some(rival)).faith,
            faith * 100
        );
        assert_eq!(
            improvement_tourism_source(r, w.state(), plot, church),
            faith
        );
    }
    let plot = PlotId::new(2082);
    let unit = crate::world::spawn_unit(&mut w, actor, cavalry, plot, None);
    let before = w.state().players().get(actor).unwrap().faith;
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(actor, Command::Combat(CombatOrder::Pillage { unit }))
        .unwrap();
    let s = sim.state();
    assert!(s.board().is_improvement_pillaged(plot));
    assert_eq!(s.players().get(actor).unwrap().faith - before, amount * 100);
    assert_eq!(improvement_tourism_source(r, s, plot, church), 0);
    assert_eq!(
        improvement_tourism_source(r, s, PlotId::new(2157), church),
        7
    );
}
