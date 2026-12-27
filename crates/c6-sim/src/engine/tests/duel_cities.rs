//! Opening and wartime city accounting on the README match's actual plots.
use crate::{
    CaptureDisposition, SimRuntime, Simulator, combat, diplomacy, economy, lifecycle, visibility,
    world::spawn_unit,
};
use c6_core::{CityId, PlayerId};
use c6_rules::{AttackMode, CityState, Leader, stock_rules};
use c6_state::{CitizenFocus, DeltaLog, GameState, ProductionItem, ProductionOrder, WorldMut};

const ROME: PlayerId = PlayerId::new(0);
const CHINA: PlayerId = PlayerId::new(1);

fn duel() -> GameState {
    let mut s = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    )
    .snapshot();
    let (r, ids) = stock_rules();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for (i, expected) in [
        None,
        None,
        Some(CityState::MohenjoDaro),
        Some(CityState::Bologna),
    ]
    .into_iter()
    .enumerate()
    {
        let owner = PlayerId::new(i as u32);
        let p = w.state().players().get(owner).unwrap();
        assert_eq!(p.city_state, expected);
        let settler = *p
            .units
            .iter()
            .find(|&&id| w.state().units().get(id).unwrap().kind == ids.settler)
            .unwrap();
        let site = lifecycle::can_found_city(r, w.state(), owner, settler).unwrap();
        lifecycle::apply_found_city(r, ids, &mut w, owner, settler, site, String::new());
    }
    s
}

fn capital(s: &GameState, owner: PlayerId) -> CityId {
    s.players().get(owner).unwrap().capital
}

#[test]
fn first_builds_feed_growth_and_expansion_immediately() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for (owner, building) in [(ROME, ids.granary), (CHINA, ids.monument)] {
        let id = capital(w.state(), owner);
        let c = w.state().cities().get(id).unwrap();
        assert_eq!(c.building_plot(ids.palace), Some(c.plot));
        assert_eq!(c.has_building(ids.monument), owner == ROME);
        assert_eq!(economy::city_net_amenities(r, w.state(), id), 1);
        let housing = economy::city_housing(r, w.state(), id);
        let before = economy::city_yields(r, w.state(), id);
        if owner == ROME {
            w.player_mut(owner).unwrap().insert_tech(ids.pottery);
        }
        let item = ProductionItem::Building(building);
        economy::can_produce(r, w.state(), id, item).unwrap();
        let cost = r.building(building).cost * 100;
        economy::queue::place_order(
            r,
            &mut w,
            id,
            ProductionOrder {
                item,
                cost,
                progress: 0,
                fraction: 0,
            },
            false,
        );
        w.edit_city(id, |c| c.queue[0].progress = cost - 100);
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(
            economy::settle_city_activation(r, &mut w, &rt, id),
            Some(item)
        );
        let c = w.state().cities().get(id).unwrap();
        let after = economy::city_yields(r, w.state(), id);
        assert_eq!(c.culture_stored, after.culture);
        if owner == ROME {
            assert_eq!(after.food, before.food + 100);
            assert_eq!(c.food_stored, after.food - 200);
            assert_eq!(economy::city_housing(r, w.state(), id), housing + 2);
        } else {
            assert_eq!(after.culture, before.culture + 216);
        }
    }
}

#[test]
fn housing_and_loyalty_scale_the_combined_rate_and_keep_q8_carry() {
    let (r, _) = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let housing = economy::city_housing(r, w.state(), id);
    w.edit_city(id, |c| {
        c.population = (housing - 1) as u16;
        c.loyalty = 50;
    });
    let net = economy::city_net_amenities(r, w.state(), id);
    w.edit_city(id, |c| c.luxury_amenities = (3 - net) as i16);
    assert_eq!(economy::city_net_amenities(r, w.state(), id), 3);
    let rt = SimRuntime::rebuild(w.state());
    for turn in 1..=4 {
        let mut opening =
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), id);
        opening.yields.food = (housing - 1) * 200 + 100;
        economy::settle_opening(r, &mut w, &rt, id, opening);
        let c = w.state().cities().get(id).unwrap();
        // Happy +10% adds 25 Q8 ticks. Halving 281 then quartering leaves 35.
        assert_eq!(
            c.food_stored * 64 + i32::from(c.food_fraction),
            turn * 35 * 25
        );
    }
    // Losing loyalty shuts off growth even with a positive growth modifier.
    w.edit_city(id, |c| c.loyalty = 25);
    let mut opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), id);
    opening.yields.food = (housing - 1) * 200 + 100;
    economy::settle_opening(r, &mut w, &rt, id, opening);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(c.food_stored * 64 + i32::from(c.food_fraction), 4 * 35 * 25);
}

#[test]
fn starvation_and_large_harvests_charge_the_new_bar_in_whole_food() {
    let mut s = duel();
    let id = capital(&s, ROME);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    assert!(economy::credit_food(&mut w, id, 1500 + 2400));
    assert_eq!(w.state().cities().get(id).unwrap().food_stored, 2400);
    w.edit_city(id, |c| c.food_stored = 100);
    assert!(economy::credit_food(&mut w, id, -200));
    assert_eq!(w.state().cities().get(id).unwrap().food_stored, 1300);
    assert!(economy::credit_food(&mut w, id, 10000));
    assert_eq!(w.state().cities().get(id).unwrap().food_stored, 2300);
}

fn capture(w: &mut WorldMut<'_>, id: CityId, owner: PlayerId) {
    let (r, ids) = stock_rules();
    w.set_active_player(owner);
    let plot = w.state().cities().get(id).unwrap().plot;
    let b = w.state().board();
    let from = b
        .geometry()
        .neighborhood(plot, 1)
        .find(|&p| {
            p != plot
                && b.is_passable_land(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    let unit = spawn_unit(r, w, owner, ids.warrior, from, None);
    w.edit_city(id, |c| c.hp = 1);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, w, &mut rt);
    let plan = combat::prepare_unit_attack(r, w.state(), &rt, owner, unit, AttackMode::Melee, plot)
        .unwrap();
    assert_eq!(
        combat::apply_unit_attack(r, w, &rt, plan).city_captured,
        Some(id)
    );
    lifecycle::ownership::resolve(r, w, id, CaptureDisposition::Keep);
}

#[test]
fn capture_moves_palace_and_recapture_rebuilds_the_city_without_duplicating_it() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let plot = w.state().cities().get(id).unwrap().plot;
    let site = w
        .state()
        .board()
        .geometry()
        .neighborhood(plot, 6)
        .find(|&p| {
            let b = w.state().board();
            b.geometry().distance(plot, p) >= 4
                && b.is_passable_land(p)
                && b.natural_wonder(p).is_none()
                && b.owner(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
        })
        .unwrap();
    let settler = spawn_unit(r, &mut w, CHINA, ids.settler, site, None);
    lifecycle::can_found_city(r, w.state(), CHINA, settler).unwrap();
    let next = lifecycle::apply_found_city(r, ids, &mut w, CHINA, settler, site, String::new());
    let housing = economy::city_housing(r, w.state(), next);
    let net = economy::city_net_amenities(r, w.state(), next);
    let before = economy::city_yields(r, w.state(), next);
    w.set_war(ROME, CHINA, true);
    w.edit_city(id, |c| {
        c.population = 4;
        c.locked_plots = c.worked_plots.clone();
        c.citizen_focus = CitizenFocus::Food;
        c.food_stored = 1000;
        c.food_fraction = 32;
        c.culture_border_count = 2;
        c.culture_stored = 200;
        c.project_yields_q8 = [256; 4];
        c.strikes_remaining = 2;
    });
    capture(&mut w, id, ROME);
    assert_eq!(capital(w.state(), CHINA), next);
    let successor = w.state().cities().get(next).unwrap();
    assert_eq!(successor.building_plot(ids.palace), Some(site));
    assert_eq!(economy::city_housing(r, w.state(), next), housing + 1);
    assert_eq!(economy::city_net_amenities(r, w.state(), next), net + 2);
    assert!(economy::city_yields(r, w.state(), next).gold >= before.gold + 500);
    let c = w.state().cities().get(id).unwrap();
    assert!(c.occupied && c.strikes_remaining == 0);
    assert_eq!((c.hp, c.loyalty, c.population), (100, 50, 3));
    assert_eq!(
        (
            c.food_stored,
            c.food_fraction,
            c.culture_stored,
            c.culture_border_count
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(c.project_yields_q8, [0; 4]);
    assert_eq!(c.citizen_focus, CitizenFocus::Balanced);
    assert!(c.locked_plots.is_empty());
    assert!(!c.has_building(ids.palace));
    let loyalty =
        |s: &GameState| diplomacy::loyalty::loyalty_per_turn_q8(r, s, &SimRuntime::rebuild(s), id);
    let with = loyalty(w.state());
    w.edit_city(id, |c| c.occupied = false);
    assert_eq!(with - loyalty(w.state()), 8 * 256);
    w.edit_city(id, |c| c.occupied = true);
    let mut sim = Simulator::from_snapshot(w.state().clone());
    sim.finish_activation(ROME, &mut Vec::new());
    assert_eq!(sim.state().cities().get(id).unwrap().hp, 120);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    capture(&mut w, id, CHINA);
    let c = w.state().cities().get(id).unwrap();
    assert!(!c.occupied && !c.has_building(ids.palace));
    assert_eq!(
        (c.owner, c.hp, c.loyalty, c.population),
        (CHINA, 100, 50, 2)
    );
    assert_eq!(capital(w.state(), CHINA), next);
    assert_eq!(w.state().players().get(CHINA).unwrap().original_capital, id);
}

#[test]
fn magnus_and_shortages_add_before_the_loyalty_multiplier() {
    use c6_rules::{GovernorKind::Magnus, GovernorPromotion::SurplusLogistics};
    let (r, _) = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.edit_governors(ROME, |gov, posts| {
        posts[Magnus as usize] = id;
        gov.earned[Magnus as usize] = 1 | SurplusLogistics.bit();
        gov.sites.push((Magnus, id, 5));
    });
    w.edit_city(id, |c| {
        c.weariness_amenities = 2;
        c.loyalty = 75;
    });
    let rt = SimRuntime::rebuild(w.state());
    let mut opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), id);
    assert_eq!(opening.amenities, -1);
    opening.yields.food = 400;
    economy::settle_opening(r, &mut w, &rt, id, opening);
    let c = w.state().cities().get(id).unwrap();
    // (+51 Surplus Logistics -38 displeased +256) * 3/4 = 201 ticks.
    assert_eq!(
        c.food_stored * 64 + i32::from(c.food_fraction),
        2 * 201 * 25
    );
}

#[test]
fn activation_refreshes_luxuries_before_production_and_growth() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let item = ProductionItem::Building(ids.monument);
    economy::queue::place_order(
        r,
        &mut w,
        id,
        ProductionOrder {
            item,
            cost: 6000,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    *w.player_mut(CHINA).unwrap().free_luxuries_mut() = vec![(ids.jeans, 1), (ids.toys, 1)];
    let before = economy::city_yields(r, w.state(), id);
    let mut sim = Simulator::from_snapshot(s);
    sim.finish_activation(ROME, &mut Vec::new());
    let c = sim.state().cities().get(id).unwrap();
    assert_eq!(c.luxury_amenities, 2);
    assert_eq!(economy::city_net_amenities(r, sim.state(), id), 3);
    assert!(c.active_order().unwrap().progress > before.production);
    assert_eq!(
        c.food_stored * 64 + i32::from(c.food_fraction),
        (before.food - 200) / 100 * 281 * 25
    );
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn prior_project_income_reaches_empire_but_not_the_next_border_expansion() {
    let (r, _) = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let culture = economy::city_yields(r, w.state(), id).culture;
    w.edit_city(id, |c| {
        c.project_yields_q8[c6_rules::ProjectYield::Culture as usize] = 10 * 256
    });
    assert!(economy::city_yields(r, w.state(), id).culture >= culture + 1000);
    let mut sim = Simulator::from_snapshot(s);
    sim.finish_activation(ROME, &mut Vec::new());
    let c = sim.state().cities().get(id).unwrap();
    assert_eq!((c.culture_border_count, c.culture_stored), (0, culture));
    assert_eq!(c.project_yields_q8, [0; 4]);
}

#[test]
fn qin_garrison_and_roman_siege_equipment_share_preview_and_live_damage() {
    let (r, i) = stock_rules();
    let start = duel();
    let city = capital(&start, CHINA);
    let plot = start.cities().get(city).unwrap().plot;
    let board = start.board();
    let from = board
        .geometry()
        .neighborhood(plot, 1)
        .find(|&p| {
            p != plot
                && board.is_passable_land(p)
                && !start.units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    for (support, bypass, percent) in [(i.battering_ram, false, 100), (i.siege_tower, true, 15)] {
        let mut s = start.clone();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_war(ROME, CHINA, true);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::Building(i.ancient_walls),
        );
        let guard = spawn_unit(r, &mut w, CHINA, i.swordsman, plot, None);
        w.edit_unit(guard, |u| u.hp = 50);
        let soldier = spawn_unit(r, &mut w, ROME, i.warrior, from, None);
        let equipment = spawn_unit(r, &mut w, ROME, support, from, None);
        let mut rt = SimRuntime::rebuild(w.state());
        visibility::refresh_all(r, &mut w, &mut rt);
        let (defense, bonus) = combat::city_defense_profile(r, w.state(), &rt, city).unwrap();
        assert_eq!(defense, 30 + bonus);
        let shot = combat::strikes::Site::City(city);
        assert!(combat::strikes::prepare(r, w.state(), &rt, CHINA, shot, equipment).is_err());
        assert!(combat::strikes::prepare(r, w.state(), &rt, CHINA, shot, soldier).is_ok());
        let plan =
            combat::prepare_unit_attack(r, w.state(), &rt, ROME, soldier, AttackMode::Melee, plot)
                .unwrap();
        let f = combat::forecast_attack(r, w.state(), &rt, plan);
        let hit =
            |roll| combat::compute_damage(f.attacker_strength, f.defender_strength, roll, 200);
        let inner = |roll| if bypass { hit(roll) } else { 1 };
        assert_eq!(f.defender_damage, inner(combat::COMBAT_FORECAST_ROLL));
        assert_eq!(
            f.wall_damage,
            hit(combat::COMBAT_FORECAST_ROLL) * percent / 100
        );
        let mut rng = w.state().rng().gameplay;
        rng.below(12);
        let hp = inner(rng.below(12) as i32);
        let wall = hit(rng.below(12) as i32) * percent / 100;
        let outcome = combat::apply_unit_attack(r, &mut w, &rt, plan);
        assert_eq!((outcome.defender_damage, outcome.wall_damage), (hp, wall));
        assert_eq!(w.state().units().get(guard).unwrap().hp, 50);
        assert_eq!(w.state().units().get(soldier).unwrap().plot, from);
        assert_eq!(w.state().rng().gameplay, rng);
    }
}
