use super::*;

fn check_city(keys: &[&str]) -> (i32, i32) {
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut owner = w.player_mut(CHINA).unwrap();
    owner.set_leader(Some(Leader::Shaka));
    owner.set_human_difficulty(None);
    let kind = r
        .leader(Some(Leader::Shaka))
        .unwrap()
        .district(i.encampment);
    let site = district(&mut w, city, kind);
    neutral(&mut w, city);
    let income = |s: &GameState| {
        let y = economy::city_yields(r, s, city);
        (y.gold, y.science)
    };
    let base = income(w.state());
    for &key in keys {
        let k = building(key);
        let preview = |s: &GameState| {
            let y = economy::building_output(r, s, city, k).unwrap();
            (y.gold, y.science)
        };
        assert_eq!(preview(w.state()), (200, 100));
        let before = income(w.state());
        economy::create_building(r, &mut w, city, k);
        let after = (before.0 + 200, before.1 + 100);
        assert_eq!(income(w.state()), after);
        w.pillage_building(city, k);
        assert_eq!(income(w.state()), before);
        assert_eq!(preview(w.state()), (200, 100));
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, &mut w, &rt, city, RepairBuilding(k));
        assert_eq!(income(w.state()), after);
    }
    w.edit_district(site, |d| d.pillaged = true);
    let end = income(w.state());
    w.player_mut(CHINA).unwrap().set_leader(None);
    assert_eq!(income(w.state()), base);
    (end.0 - base.0, end.1 - base.1)
}

#[test]
fn ikanda_building_grants_follow_each_operating_building_and_owner() {
    for first in ["barracks", "stable"] {
        assert_eq!(
            check_city(&[first, "armory", "military_academy"]),
            (600, 300)
        );
    }
}

#[test]
#[ignore = "requires scripts/gotm/extract.py output for 776661 and 777255"]
fn gotm_222_ikanda_building_lines() {
    let data: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_222").unwrap()).unwrap(),
    )
    .unwrap();
    assert_eq!(data["seat"]["leader"], "LEADER_SHAKA");
    // Restrict to founded cities. Construction records do not establish repair status.
    let mut sites = vec![];
    let mut total = (0, 0);
    for c in data["cities"].as_array().unwrap() {
        if c["founded"].is_null()
            || !c["districts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["type"] == "DISTRICT_IKANDA" && d["complete"] == true)
        {
            continue;
        }
        let keys: Vec<_> = ["barracks", "stable", "armory", "military_academy"]
            .into_iter()
            .filter(|key| {
                let name = format!("BUILDING_{}", key.to_uppercase());
                c["buildings"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|b| b == &name)
            })
            .collect();
        let y = check_city(&keys);
        sites.push((c["plot"].as_u64().unwrap(), keys.len()));
        total.0 += y.0;
        total.1 += y.1;
    }
    sites.sort_unstable();
    assert_eq!(
        sites,
        [(1064, 0), (1510, 3), (1578, 3), (1798, 3), (2026, 1)]
    );
    assert_eq!(total, (2000, 1000));
}

#[test]
fn erased_building_grants_survive_policy_edits_and_reset_on_recapture() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(CHINA).unwrap().set_leader(Some(Leader::Shaka));
    w.player_mut(CHINA).unwrap().set_human_difficulty(None);
    let kind = r
        .leader(Some(Leader::Shaka))
        .unwrap()
        .district(i.encampment);
    district(&mut w, city, kind);
    let academy = building("military_academy");
    economy::create_building(r, &mut w, city, academy);
    let preview = |s: &GameState| {
        let y = economy::building_output(r, s, city, academy).unwrap();
        (y.gold, y.science, y.culture)
    };
    policy(&mut w, "military_research");
    policy(&mut w, "third_alternative");
    neutral(&mut w, city);
    assert_eq!(preview(w.state()), (600, 300, 200));
    let give = |w: &mut WorldMut<'_>, to| {
        crate::lifecycle::ownership::transfer(r, w, city, to, 100);
        neutral(w, city);
    };
    give(&mut w, ROME);
    give(&mut w, CHINA);
    assert_eq!(preview(w.state()), (0, 0, 0));
    w.player_mut(CHINA).unwrap().set_policy_slots(&[]);
    assert_eq!(preview(w.state()), (-400, -200, -200));
    let income = |s: &GameState| {
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, s), city).income
    };
    let before = income(w.state());
    w.pillage_building(city, academy);
    let after = income(w.state());
    assert_eq!(after.gold - before.gold, 4 * 256);
    assert_eq!(after.science - before.science, 2 * 256);
    assert_eq!(after.culture - before.culture, 2 * 256);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, &mut w, &rt, city, RepairBuilding(academy));
    assert_eq!(income(w.state()), before);
    policy(&mut w, "third_alternative");
    assert_eq!(preview(w.state()), (0, -200, 0));
    give(&mut w, ROME);
    give(&mut w, CHINA);
    assert_eq!(preview(w.state()), (0, 0, 0));
    policy(&mut w, "military_research");
    assert_eq!(preview(w.state()), (0, 200, 0));
}
