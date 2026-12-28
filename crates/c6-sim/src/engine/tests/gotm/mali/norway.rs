//! GOTM 226 seat 4. The two unique moments are recorded, the action sequence is controlled.
use super::*;
use crate::{diplomacy::levy, modifiers, movement, world::spawn_unit};
use c6_rules::{AttackMode, RuleFlag};
use c6_state::MomentKey;

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_varangian_unique_moments() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let owner = PlayerId::new(4);
    let leader = r.leader(Some(Leader::HaraldVarangian)).unwrap();
    crate::traits::initialize(r, &mut w, owner, leader);
    let church = leader.building(i.temple);
    let guard = leader.unit(r.unit(i.swordsman).upgrade_to.unwrap());
    assert_eq!(r.building(church).collection_index, 13);
    assert_eq!(r.unit(guard).collection_index, 43);
    assert_eq!(leader.unit(i.galley), i.galley);
    let record = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["owner"] == 4 && v["plot"] == 815)
        .unwrap();
    assert_eq!(record["BuildingsBuiltByType"]["BUILDING_STAVE_CHURCH"], 1);
    assert_eq!(record["BuildingsConstructed"]["110"], 3);
    assert_eq!(record["BuildingsConstructed"]["111"], 4);
    let mut found = |turn, site| {
        w.set_turn(turn);
        let p = PlotId::new(site);
        let settler = spawn_unit(r, &mut w, owner, i.settler, p, None);
        crate::lifecycle::apply_found_city(r, i, &mut w, owner, settler, p, String::new())
    };
    found(2, 896);
    let city = found(6, 815);
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    // Serial 201 is a Galley. Neither ship nor Swordsman has recorded coordinates.
    w.set_turn(39);
    let before = score(w.state());
    let ship = spawn_unit(
        r,
        &mut w,
        owner,
        leader.unit(i.galley),
        PlotId::new(982),
        None,
    );
    crate::progression::unit_created(r, &mut w, ship);
    assert_eq!(score(w.state()), before + 3);
    // Seat 6 already earned the world iron award on T56. Norway earned
    // its personal award on T90, before creating the first Berserker.
    w.set_turn(56);
    w.remember_moment(PlayerId::new(6), MomentKey::StrategicUnit(i.iron));
    w.set_turn(90);
    let before = score(w.state());
    let sword = spawn_unit(r, &mut w, owner, i.swordsman, PlotId::new(896), None);
    crate::progression::unit_created(r, &mut w, sword);
    assert_eq!(score(w.state()), before + 1);
    let plot = PlotId::new(899);
    assert_eq!(pair["end"]["plots"][899]["saved_owner"], 4);
    w.claim_plot_for_city(city, plot);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District {
            kind: i.holy_site,
            plot,
        },
    );
    w.add_city_building(city, i.shrine);
    w.player_mut(owner)
        .unwrap()
        .insert_civic(r.building(church).prereq_civic.unwrap());
    w.set_turn(110);
    let before = score(w.state());
    let item = ProductionItem::Building(church);
    economy::can_produce(r, w.state(), city, item).unwrap();
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(r, &mut w, &rt, city, item);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueBuilding(church)))
    );
    w.set_turn(138);
    let mut p = w.player_mut(owner).unwrap();
    p.insert_tech(r.unit(guard).prereq_tech.unwrap());
    p.strategic_stock_mut()[i.iron.index()] = 10;
    economy::can_produce(r, w.state(), city, ProductionItem::Unit(guard)).unwrap();
    let before = score(w.state());
    let id = spawn_unit(r, &mut w, owner, guard, PlotId::new(815), None);
    crate::progression::unit_created(r, &mut w, id);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueUnit(guard)))
    );
}

#[test]
fn gotm_226_varangian_levy_and_kill_rewards() {
    let (r, i) = stock_rules();
    let (mut s, _) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    w.player_mut(a)
        .unwrap()
        .set_leader(Some(Leader::HaraldVarangian));
    let mut add = |kind| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            kind,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ))
    };
    let minor = add(PlayerKind::CityState);
    let b = add(PlayerKind::Major);
    w.set_met(a, minor);
    w.add_envoys(a, minor, 3);
    spawn_unit(r, &mut w, minor, i.warrior, PlotId::new(36), None);
    spawn_unit(r, &mut w, minor, i.battering_ram, PlotId::new(37), None);
    let own = spawn_unit(r, &mut w, a, i.swordsman, PlotId::new(56), None);
    let victim = spawn_unit(r, &mut w, b, i.swordsman, PlotId::new(46), None);
    let price = levy::cost(r, w.state(), a, minor).unwrap();
    assert_eq!(price, 2600);
    levy::apply(r, &mut w, a, minor, price);
    assert_eq!(
        economy::treasury::gold_budget(r, i, w.state(), a).maintenance,
        0
    );
    let troops = w.state().diplomacy().levies()[0].units.clone();
    let find = |kind| {
        troops
            .iter()
            .copied()
            .find(|&id| w.state().units().get(id).unwrap().kind == kind)
            .unwrap()
    };
    let ram = find(i.battering_ram);
    let warrior = find(i.warrior);
    let rewards = |s: &GameState| {
        let p = s.players().get(a).unwrap();
        (p.faith, p.science_overflow, p.culture_overflow)
    };
    for id in [own, ram, warrior] {
        crate::traits::kill(r, &mut w, id, victim);
        assert_eq!(
            rewards(w.state()),
            if id == warrior {
                (1700, 1700, 1700)
            } else {
                (0, 0, 0)
            }
        );
    }
}

#[test]
fn gotm_226_knarr_and_berserker() {
    let (r, i) = stock_rules();
    let (mut s, city) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    let b = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let sea = PlotId::new(10);
    w.set_terrain(sea, Terrain::Coast, false);
    let ship = spawn_unit(r, &mut w, a, i.galley, sea, None);
    let ability =
        |s: &GameState, id, flag| modifiers::has_ability(r, s, s.units().get(id).unwrap(), flag);
    let tile = PlotId::new(56);
    w.claim_plot_for_city(city, tile);
    let kind = r
        .leader(Some(Leader::HaraldVarangian))
        .unwrap()
        .unit(r.unit(i.swordsman).upgrade_to.unwrap());
    w.player_mut(b).unwrap().strategic_stock_mut()[i.iron.index()] = 1;
    let unit = spawn_unit(r, &mut w, b, kind, tile, None);
    let moves = |s: &GameState| movement::max_movement(r, s, unit);
    assert_eq!(moves(w.state()), c6_core::MovementPoints::from_whole(2));
    w.set_war(a, b, true);
    assert_eq!(moves(w.state()), c6_core::MovementPoints::from_whole(4));
    let rt = SimRuntime::rebuild(w.state());
    let strength = |attacking, method| {
        crate::combat::evaluate_unit_strength(
            r,
            w.state(),
            &rt,
            unit,
            attacking,
            method,
            None,
            tile,
            tile,
        )
    };
    assert_eq!(strength(true, AttackMode::Melee), 58);
    assert_eq!(strength(false, AttackMode::Melee), 43);
    assert_eq!(strength(false, AttackMode::Ranged), 48);
    let builder = spawn_unit(r, &mut w, a, i.builder, PlotId::new(54), None);
    for leader in [Leader::Harald, Leader::HaraldVarangian] {
        w.player_mut(a).unwrap().set_leader(Some(leader));
        assert!(ability(w.state(), builder, RuleFlag::IgnoreShores));
        assert_eq!(
            ability(w.state(), ship, RuleFlag::ConductCoastalRaid),
            leader == Leader::Harald
        );
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(
            crate::engine::healing::rate(r, w.state(), &rt, w.state().units().get(ship).unwrap()),
            10
        );
    }
    assert!(!ability(w.state(), ship, RuleFlag::OceanAccess));
    w.player_mut(a).unwrap().insert_tech(i.shipbuilding);
    assert!(ability(w.state(), ship, RuleFlag::OceanAccess));
}

#[test]
fn gotm_226_berserker_projected_refill_distinguishes_peace_and_war() {
    use c6_core::MovementPoints;
    let (r, i) = stock_rules();
    let (mut s, city) = synthetic_capital();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let a = PlayerId::new(0);
    let b = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let tile = PlotId::new(56);
    w.claim_plot_for_city(city, tile);
    let kind = r
        .leader(Some(Leader::HaraldVarangian))
        .unwrap()
        .unit(r.unit(i.swordsman).upgrade_to.unwrap());
    let unit = spawn_unit(r, &mut w, b, kind, tile, None);
    w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
    for war in [false, true] {
        if war {
            w.set_war(a, b, true);
        }
        for feature in [Feature::None, Feature::Woods] {
            w.set_feature(tile, feature);
            let s = w.state();
            let mut rt = SimRuntime::rebuild(s);
            let step = movement::tactical_reach(r, s, &mut rt, unit, movement::NavView::Actual, 2)
                .iter()
                .find(|a| a.plot == PlotId::new(57))
                .unwrap();
            assert_eq!(
                (step.turn, step.remaining),
                (1, MovementPoints::from_whole(if war { 3 } else { 1 }))
            );
        }
    }
}
