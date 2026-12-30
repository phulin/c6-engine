use super::*;
use c6_core::DistrictKind;

fn check_city(keys: &[&str]) -> (i32, i32) {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = w.player_mut(CHINA).unwrap();
    owner.facts.leader = Some(Leader::Shaka);
    owner.set_human_difficulty(None);
    let kind = r
        .leader(Some(Leader::Shaka))
        .unwrap()
        .district(DistrictKind::Encampment);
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
        economy::create_building(&mut w, city, k);
        let after = (before.0 + 200, before.1 + 100);
        assert_eq!(income(w.state()), after);
        w.pillage_building(city, k);
        assert_eq!(income(w.state()), before);
        assert_eq!(preview(w.state()), (200, 100));
        economy::complete_item(&mut w, city, RepairBuilding(k));
        assert_eq!(income(w.state()), after);
    }
    w.edit_district(site, |d| d.pillaged = true);
    let end = income(w.state());
    w.player_facts_mut(CHINA).unwrap().leader = None;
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
fn erased_building_grants_survive_policy_edits_and_reset_on_recapture() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_facts_mut(CHINA).unwrap().leader = Some(Leader::Shaka);
    w.player_mut(CHINA).unwrap().set_human_difficulty(None);
    let kind = r
        .leader(Some(Leader::Shaka))
        .unwrap()
        .district(DistrictKind::Encampment);
    district(&mut w, city, kind);
    let academy = building("military_academy");
    economy::create_building(&mut w, city, academy);
    let preview = |s: &GameState| {
        let y = economy::building_output(r, s, city, academy).unwrap();
        (y.gold, y.science, y.culture)
    };
    policy(&mut w, "military_research");
    policy(&mut w, "third_alternative");
    neutral(&mut w, city);
    assert_eq!(preview(w.state()), (600, 300, 200));
    let give = |w: &mut WorldMut<'_>, to| {
        crate::lifecycle::ownership::transfer(w, city, to, 100);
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
    economy::complete_item(&mut w, city, RepairBuilding(academy));
    assert_eq!(income(w.state()), before);
    policy(&mut w, "third_alternative");
    assert_eq!(preview(w.state()), (0, -200, 0));
    give(&mut w, ROME);
    give(&mut w, CHINA);
    assert_eq!(preview(w.state()), (0, 0, 0));
    policy(&mut w, "military_research");
    assert_eq!(preview(w.state()), (0, 200, 0));
}
