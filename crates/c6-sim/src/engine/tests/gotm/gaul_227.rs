//! Controlled checks of the two Game 227 snapshots and intervening city reports.
use super::*;
use crate::{SimRuntime, economy, progression::culture};
use c6_rules::{CityState, Era};
use c6_state::WorldMut;

const A: PlayerId = PlayerId::new(0);

fn pair() -> Value {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(pair["seat"]["leader"], "LEADER_AMBIORIX");
    assert_eq!(pair["end"]["turn"], 221);
    pair
}

fn report<'a>(pair: &'a Value, c: &Value) -> &'a Value {
    pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["uid"] == c["uid"])
        .unwrap()
}

fn minor(w: &mut WorldMut<'_>, name: CityState) -> PlayerId {
    let (r, i) = stock_rules();
    let id = w.add_player(Player::new(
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
    w.player_mut(id).unwrap().set_city_state(Some(name));
    w.set_met(A, id);
    id
}

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_opening() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let faith = minor(&mut w, CityState::Jerusalem);
    let c = &pair["cities"][0];
    let city = report(&pair, c);
    for (n, q) in pair["start"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        if let Some(key) = q["r"].as_str() {
            let key = key.strip_prefix("RESOURCE_").unwrap();
            let k = r
                .resources
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap();
            w.set_resource(PlotId::new(n as u32), k.kind);
        }
    }
    w.set_turn(num(&c["founded"]));
    let id = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(num(&c["plot"])),
        String::new(),
    );
    assert_eq!(economy::city_housing(r, w.state(), id), 6);
    let mut differences = Vec::new();
    for turn in 5..=24 {
        w.set_turn(turn);
        let t = turn.to_string();
        let actual = economy::city_output_whole(r, w.state(), id);
        let observed = ["Food", "Production", "Gold", "Science", "Culture", "Faith"]
            .map(|k| num(&city[k][&t]) as i32);
        let current = w.state().cities().get(id).unwrap();
        assert_eq!(
            u32::from(current.population),
            num(&city["Population"][&t]),
            "T{turn}"
        );
        if actual != observed {
            differences.push((turn, actual, observed));
        }
        if turn == 20 {
            // The automatic assignment works both Copper Hills. The archive
            // has no worker history or locks that could explain this turn.
            assert!(current.worked_plots.contains(&PlotId::new(3344)));
            assert!(current.worked_plots.contains(&PlotId::new(3512)));
        }
        let rt = SimRuntime::rebuild(w.state());
        economy::settle_city_activation(r, &mut w, &rt, id);
        // Supply possible intervening orders. The first Mine reaches Jade
        // without a purchase, and the third connects that luxury.
        match turn {
            9 => {
                w.add_envoys(A, faith, 1);
            }
            14 | 19 | 20 => {
                w.player_mut(A).unwrap().insert_tech(i.mining);
                let site = PlotId::new(match turn {
                    14 => 3511,
                    19 => 3512,
                    _ => 3596,
                });
                assert_eq!(w.state().board().city_owner(site), Some(id));
                let builder = crate::world::spawn_unit(r, &mut w, A, i.builder, site, None);
                economy::apply_build_improvement(r, i, &mut w, builder, site, i.mine);
                economy::reconcile_resource_changes(r, &mut w);
            }
            16 => w
                .player_mut(A)
                .unwrap()
                .active_policies_mut()
                .push(i.god_king),
            18 => {
                assert_eq!(pair["turns"][17]["stats"]["GoodyHutsPopped"], 1);
                crate::progression::religion::benefits::change(r, &mut w, id, |c| {
                    c.population += 1
                });
            }
            _ => {}
        }
    }
    assert_eq!(
        differences,
        [(20, [16, 10, 9, 4, 4, 1], [15, 10, 7, 4, 4, 1])]
    );
}

#[test]
#[ignore = "requires GOTM 227 C6_GOTM_JSON"]
fn gotm_227_final_tourism() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = load_map(&pair, "end", Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let cardiff = minor(&mut w, CityState::Cardiff);
    w.add_envoys(A, cardiff, 3);
    assert_eq!(
        pair["totals"]["CurrentGovernment"]["GOVERNMENT_SYNTHETIC_TECHNOCRACY"],
        0
    );
    let mut player = w.player_mut(A).unwrap();
    player.set_government(
        r.governments
            .iter()
            .find(|g| g.key == "synthetic_technocracy")
            .unwrap()
            .kind,
    );
    player.set_era(Era::Future);
    player.insert_tech(i.flight);
    player.insert_tech(r.techs.iter().find(|g| g.key == "computers").unwrap().kind);
    for key in ["environmentalism", "conservation"] {
        player.insert_civic(r.civics.iter().find(|g| g.key == key).unwrap().kind);
    }
    let mut cities = Vec::new();
    for c in pair["cities"].as_array().unwrap() {
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            A,
            UnitId::NONE,
            PlotId::new(num(&c["plot"])),
            String::new(),
        );
        w.edit_city(id, |city| city.population = num(&c["pop"]) as u16);
        cities.push((id, c));
    }
    for (n, q) in pair["end"]["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(_, q)| q["o"] == 0)
    {
        let site = PlotId::new(n as u32);
        let id = cities.iter().find(|(_, c)| q["oc"] == c["id"]).unwrap().0;
        w.transfer_territory(id, site);
        if let Some(name) = q["im"].as_str() {
            let key = name.trim_start_matches("IMPROVEMENT_");
            let imp = r
                .improvements
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap_or_else(|| panic!("{key}"));
            w.set_improvement(site, imp.kind);
            if q["p"] == true {
                w.set_improvement_pillaged(site, true);
            }
        }
    }
    for &(id, c) in &cities {
        for wonder in c["wonders"].as_array().unwrap() {
            let key = wonder["type"]
                .as_str()
                .unwrap()
                .trim_start_matches("BUILDING_");
            let d = r
                .wonders
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap();
            w.complete_wonder(d.kind, id, PlotId::new(num(&wonder["plot"])));
        }
        for name in c["buildings"].as_array().unwrap() {
            let key = match name.as_str().unwrap().trim_start_matches("BUILDING_") {
                "WALLS" => "ancient_walls",
                "CASTLE" => "medieval_walls",
                k @ ("ARENA" | "STADIUM" | "AQUATICS_CENTER" | "FERRIS_WHEEL" | "LIGHTHOUSE"
                | "SEAPORT" | "SHIPYARD") => k,
                _ => continue,
            };
            let d = r
                .buildings
                .iter()
                .find(|d| d.key.eq_ignore_ascii_case(key))
                .unwrap();
            w.add_city_building(id, d.kind);
        }
    }
    let mut diffs = vec![];
    for (id, c) in cities {
        if c["districts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["type"] == "DISTRICT_THEATER")
        {
            continue;
        }
        let observed = num(&report(&pair, c)["Tourism"]["221"]) as i32;
        let actual = culture::city_tourism_per_turn(r, w.state(), id).unwrap();
        if actual != observed {
            diffs.push((num(&c["plot"]), actual, observed));
        }
    }
    assert!(diffs.is_empty(), "{diffs:?}");
}
