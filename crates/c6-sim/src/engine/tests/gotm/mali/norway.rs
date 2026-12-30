//! GOTM 226 seat 4. The two unique moments are recorded, the action sequence is controlled.
use super::*;
use crate::state::MomentKey;
use crate::{diplomacy::levy, modifiers, movement, world::spawn_unit};
use c6_core::{BeliefId, BuildingKind, DistrictKind, GovernmentKind, ResourceKind, UnitKind};
use c6_rules::{AttackMode, RuleFlag};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_varangian_unique_moments() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(4);
    let leader = r.leader(Some(Leader::HaraldVarangian)).unwrap();
    crate::traits::initialize(&mut w, owner, leader);
    let church = leader.building(BuildingKind::Temple);
    let guard = leader.unit(r.unit(UnitKind::Swordsman).upgrade_to.unwrap());
    assert_eq!(r.building(church).collection_index, 13);
    assert_eq!(r.unit(guard).collection_index, 43);
    assert_eq!(leader.unit(UnitKind::Galley), UnitKind::Galley);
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
        let settler = spawn_unit(&mut w, owner, UnitKind::Settler, p, None);
        crate::lifecycle::apply_found_city(&mut w, owner, settler, p, String::new())
    };
    found(2, 896);
    let city = found(6, 815);
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    // Serial 201 is a Galley. Neither ship nor Swordsman has recorded coordinates.
    w.set_turn(39);
    let before = score(w.state());
    let ship = spawn_unit(
        &mut w,
        owner,
        leader.unit(UnitKind::Galley),
        PlotId::new(982),
        None,
    );
    crate::progression::unit_created(&mut w, ship);
    assert_eq!(score(w.state()), before + 3);
    // Seat 6 already earned the world iron award on T56. Norway earned
    // its personal award on T90, before creating the first Berserker.
    w.set_turn(56);
    w.remember_moment(
        PlayerId::new(6),
        MomentKey::StrategicUnit(ResourceKind::Iron),
    );
    w.set_turn(90);
    let before = score(w.state());
    let sword = spawn_unit(&mut w, owner, UnitKind::Swordsman, PlotId::new(896), None);
    crate::progression::unit_created(&mut w, sword);
    assert_eq!(score(w.state()), before + 1);
    let plot = PlotId::new(899);
    assert_eq!(pair["end"]["plots"][899]["saved_owner"], 4);
    w.claim_plot_for_city(city, plot);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: DistrictKind::HolySite,
            plot,
        },
    );
    w.add_city_building(city, BuildingKind::Shrine);
    w.player_mut(owner)
        .unwrap()
        .insert_civic(r.building(church).prereq_civic.unwrap());
    w.set_turn(110);
    let before = score(w.state());
    let item = ProductionItem::Building(church);
    economy::can_produce(r, w.state(), city, item).unwrap();
    economy::complete_item(&mut w, city, item);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueBuilding(church)))
    );
    w.set_turn(138);
    let mut p = w.player_mut(owner).unwrap();
    p.insert_tech(r.unit(guard).prereq_tech.unwrap());
    p.strategic_stock_mut()[ResourceKind::Iron.index()] = 10;
    economy::can_produce(r, w.state(), city, ProductionItem::Unit(guard)).unwrap();
    let before = score(w.state());
    let id = spawn_unit(&mut w, owner, guard, PlotId::new(815), None);
    crate::progression::unit_created(&mut w, id);
    assert_eq!(score(w.state()), before + 4);
    assert!(
        w.state()
            .history()
            .contains(&(owner, MomentKey::UniqueUnit(guard)))
    );
}

#[test]
fn gotm_226_varangian_levy_and_kill_rewards() {
    let r = stock_rules();
    let (mut s, _) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
            GovernmentKind::Chiefdom,
        ))
    };
    let minor = add(PlayerKind::CityState);
    let b = add(PlayerKind::Major);
    w.set_met(a, minor);
    w.add_envoys(a, minor, 3);
    spawn_unit(&mut w, minor, UnitKind::Warrior, PlotId::new(36), None);
    spawn_unit(&mut w, minor, UnitKind::BatteringRam, PlotId::new(37), None);
    let own = spawn_unit(&mut w, a, UnitKind::Swordsman, PlotId::new(56), None);
    let victim = spawn_unit(&mut w, b, UnitKind::Swordsman, PlotId::new(46), None);
    let price = levy::cost(r, w.state(), a, minor).unwrap();
    assert_eq!(price, 2600);
    levy::apply(&mut w, a, minor, price);
    assert_eq!(
        economy::treasury::gold_budget(r, w.state(), a).maintenance,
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
    let ram = find(UnitKind::BatteringRam);
    let warrior = find(UnitKind::Warrior);
    let rewards = |s: &GameState| {
        let p = s.players().get(a).unwrap();
        (p.faith, p.science_overflow, p.culture_overflow)
    };
    for id in [own, ram, warrior] {
        crate::traits::kill(&mut w, id, victim);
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
    let r = stock_rules();
    let (mut s, city) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
        GovernmentKind::Chiefdom,
    ));
    let sea = PlotId::new(10);
    w.set_terrain(sea, Terrain::Coast, false);
    let ship = spawn_unit(&mut w, a, UnitKind::Galley, sea, None);
    let ability =
        |s: &GameState, id, flag| modifiers::has_ability(r, s, s.units().get(id).unwrap(), flag);
    let tile = PlotId::new(56);
    w.claim_plot_for_city(city, tile);
    let kind = r
        .leader(Some(Leader::HaraldVarangian))
        .unwrap()
        .unit(r.unit(UnitKind::Swordsman).upgrade_to.unwrap());
    w.player_mut(b).unwrap().strategic_stock_mut()[ResourceKind::Iron.index()] = 1;
    let unit = spawn_unit(&mut w, b, kind, tile, None);
    let moves = |s: &GameState| movement::max_movement(r, s, unit);
    assert_eq!(moves(w.state()), c6_core::MovementPoints::from_whole(2));
    w.set_war(a, b, true);
    assert_eq!(moves(w.state()), c6_core::MovementPoints::from_whole(4));
    let rt = SimRuntime::rebuild(w.state());
    let strength = |attacking, method| {
        crate::combat::evaluate_unit_strength(
            crate::World::from_parts(r, w.state(), &rt),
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
    let builder = spawn_unit(&mut w, a, UnitKind::Builder, PlotId::new(54), None);
    for leader in [Leader::Harald, Leader::HaraldVarangian] {
        w.player_mut(a).unwrap().set_leader(Some(leader));
        assert!(ability(w.state(), builder, RuleFlag::IgnoreShores));
        assert_eq!(
            ability(w.state(), ship, RuleFlag::ConductCoastalRaid),
            leader == Leader::Harald
        );
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(
            crate::engine::healing::rate(
                crate::World::from_parts(r, w.state(), &rt),
                w.state().units().get(ship).unwrap()
            ),
            10
        );
    }
    assert!(!ability(w.state(), ship, RuleFlag::OceanAccess));
    w.player_mut(a)
        .unwrap()
        .insert_tech(c6_core::TechKind::Shipbuilding);
    assert!(ability(w.state(), ship, RuleFlag::OceanAccess));
}

#[test]
fn gotm_226_berserker_projected_refill_distinguishes_peace_and_war() {
    use c6_core::MovementPoints;
    let r = stock_rules();
    let (mut s, city) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
        GovernmentKind::Chiefdom,
    ));
    let tile = PlotId::new(56);
    w.claim_plot_for_city(city, tile);
    let kind = r
        .leader(Some(Leader::HaraldVarangian))
        .unwrap()
        .unit(r.unit(UnitKind::Swordsman).upgrade_to.unwrap());
    let unit = spawn_unit(&mut w, b, kind, tile, None);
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

#[test]
fn gotm_226_belief_indices() {
    let r = stock_rules();
    let ids: Vec<_> = (0..59)
        .map(|n| r.belief_by_collection_index(n).unwrap())
        .collect();
    assert_eq!(ids.len(), r.beliefs.len());
    assert!(r.beliefs.iter().all(|b| ids.contains(&b.id)));
    assert!(r.belief_by_collection_index(59).is_none());
    assert_eq!(ids[18], BeliefId::FertilityRites);
    assert_eq!(ids[19], BeliefId::ReligiousSettlements);
    assert_eq!(ids[29], BeliefId::ChoralMusic);
    assert_eq!(ids[44], BeliefId::Tithe);
    assert_eq!(
        [19, 1, 14, 18, 0, 15, 2, 21].map(|n| r.belief(ids[n]).key.as_str()),
        [
            "religious_settlements",
            "desert_folklore",
            "god_of_the_forge",
            "fertility_rites",
            "dance_of_the_aurora",
            "initiation_rites",
            "sacred_path",
            "earth_goddess",
        ]
    );
    let mut custom = r.rules.clone();
    custom.beliefs.remove(ids[0].index());
    assert_eq!(custom.belief_by_collection_index(0), None);
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_norway_religion() {
    use crate::progression::{culture, religion};
    use c6_rules::{CityState, ReligionKind};
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut state = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let owner = PlayerId::new(4);
    let leader = r.leader(Some(Leader::HaraldVarangian)).unwrap();
    crate::traits::initialize(&mut w, owner, leader);
    w.player_mut(owner)
        .unwrap()
        .set_computer_difficulty(Some(Difficulty::Deity));
    let belief = |n| r.belief_by_collection_index(n).unwrap();
    let record = |plot: u32| {
        pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["owner"] == 4 && v["plot"] == plot)
            .unwrap()
    };
    let mut found = |turn, n| {
        w.set_turn(turn);
        let p = PlotId::new(n);
        let u = spawn_unit(&mut w, owner, UnitKind::Settler, p, None);
        crate::lifecycle::apply_found_city(&mut w, owner, u, p, String::new())
    };
    let capital = found(2, 896);
    let second = found(6, 815);
    let holy = found(12, 725);
    let complete = |w: &mut crate::WorldMut<'_>, city, item| {
        economy::complete_item(w, city, item);
    };
    let score = |s: &GameState| s.players().get(owner).unwrap().ages.era_score;
    let site = PlotId::new(641);
    let faith = |s: &GameState| economy::city_output_whole(r, s, holy)[5];
    let adjacency = |s: &GameState, p| {
        economy::district_adjacency_yields(r, s, DistrictKind::HolySite, p).faith
    };
    // T22 is the first positive Faith sample. No luxury supply is modeled here.
    w.set_turn(21);
    assert_eq!(economy::city_net_amenities(r, w.state(), holy), -1);
    complete(
        &mut w,
        holy,
        ProductionItem::District {
            kind: DistrictKind::HolySite,
            plot: site,
        },
    );
    assert_eq!(adjacency(w.state(), site), 200);
    assert_eq!(record(725)["Faith"]["22"], faith(w.state()));
    w.set_turn(23);
    w.claim_pantheon(PlayerId::new(0), belief(19));
    w.player_mut(owner).unwrap().set_faith(2500);
    religion::select_pantheon_founder(&mut w);
    religion::can_found_pantheon(r, w.state(), owner, belief(0)).unwrap();
    let before = score(w.state());
    religion::apply_found_pantheon(&mut w, owner, belief(0));
    assert_eq!(score(w.state()), before + 1);
    assert_eq!(adjacency(w.state(), site), 600);
    assert_eq!(record(725)["Faith"]["24"], faith(w.state()));
    assert!(
        !w.state()
            .history()
            .contains(&(owner, MomentKey::HighAdjacency(DistrictKind::HolySite)))
    );

    w.set_turn(25);
    let before = score(w.state());
    complete(
        &mut w,
        capital,
        ProductionItem::Wonder {
            kind: c6_core::WonderKind::Stonehenge,
            plot: PlotId::new(897),
        },
    );
    assert_eq!(score(w.state()), before + 5);
    let (prophet, u) = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == owner && u.kind == UnitKind::GreatProphet)
        .unwrap();
    assert_eq!(u.plot, PlotId::new(725));
    // Supply the move to the district. The ledger dates the creation and founding only.
    w.move_unit(prophet, site);
    assert_eq!(
        religion::can_found_religion(r, w.state(), owner, prophet, belief(33), belief(29)),
        Ok(holy)
    );
    let id = religion::found(
        &mut w,
        owner,
        prophet,
        holy,
        ReligionKind::Orthodoxy.identity(None).unwrap(),
        [belief(33), belief(29)],
    );
    assert_eq!(score(w.state()), before + 8);
    assert_eq!(
        record(725)["Tourism"]["26"],
        culture::city_tourism_per_turn(r, w.state(), holy).unwrap()
    );
    let pressure = |s: &GameState| religion::city_pressure_q8(r, s, capital, second);
    assert_eq!(pressure(w.state()), Some((id, 512)));
    // T32 is the first suzerainty. Its exact token total is unknown.
    w.set_turn(32);
    let minor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::CityState,
        w.state().board().plot_count(),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        GovernmentKind::Chiefdom,
    ));
    w.player_mut(minor)
        .unwrap()
        .set_city_state(Some(CityState::Jerusalem));
    w.set_met(owner, minor);
    w.add_envoys(owner, minor, 3);
    assert_eq!(pressure(w.state()), Some((id, 1024)));
    w.set_turn(62);
    let center = PlotId::new(1239);
    let settler = spawn_unit(&mut w, owner, UnitKind::Settler, center, None);
    let west = crate::lifecycle::apply_found_city(&mut w, owner, settler, center, String::new());
    w.set_turn(83);
    let uluru = PlotId::new(1241);
    w.claim_plot_for_city(west, uluru);
    let before = score(w.state());
    complete(
        &mut w,
        west,
        ProductionItem::District {
            kind: DistrictKind::HolySite,
            plot: uluru,
        },
    );
    assert_eq!(adjacency(w.state(), uluru), 300);
    assert_eq!(score(w.state()), before + 3);
    let church = leader.building(BuildingKind::Temple);
    let south = PlotId::new(899);
    complete(
        &mut w,
        second,
        ProductionItem::District {
            kind: DistrictKind::HolySite,
            plot: south,
        },
    );
    w.add_city_building(second, BuildingKind::Shrine);
    // Supply a following city and neutral amenities to isolate the two building effects.
    w.edit_city(second, |c| {
        c.found_religion(id);
        c.luxury_amenities = 1;
    });
    w.set_turn(110);
    assert_eq!(adjacency(w.state(), south), 100);
    let displayed = |s: &GameState| economy::city_output_whole(r, s, second);
    let early = displayed(w.state());
    assert_eq!(record(815)["Faith"]["110"], early[5]);
    let output = |s: &GameState| economy::city_yields(r, s, second);
    let old = output(w.state());
    complete(&mut w, second, ProductionItem::Building(church));
    assert_eq!(adjacency(w.state(), south), 100);
    let new = output(w.state());
    // A three-envoy religious bonus raises the church's four Faith to six.
    // Deity adds 40 percent to the city's total, truncating in Q8.
    let late = displayed(w.state());
    assert_eq!(record(815)["Faith"]["111"], late[5]);
    assert_eq!((old.faith, new.faith), (559, 1400));
    assert_eq!(new.culture - old.culture, 560);
    let meeting = r.belief(belief(33)).worship_building.unwrap();
    economy::can_produce(r, w.state(), second, ProductionItem::Building(meeting)).unwrap();

    // The other church borders three opening Woods. Plot 726 has no
    // Woods at submission, but its removal date is unknown.
    w.add_city_building(holy, BuildingKind::Shrine);
    w.add_city_building(holy, church);
    assert_eq!(adjacency(w.state(), site), 900);
    w.set_feature(PlotId::new(726), Feature::None);
    assert_eq!(adjacency(w.state(), site), 800);
}
