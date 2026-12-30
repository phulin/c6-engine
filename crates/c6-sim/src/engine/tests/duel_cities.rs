//! Opening and wartime city accounting on the README match's actual plots.
use crate::WorldMut;
use crate::state::{CitizenFocus, GameState, ProductionItem, ProductionOrder};
use crate::{
    CaptureDisposition, SimRuntime, Simulator, combat, diplomacy, economy, lifecycle, visibility,
    world::spawn_unit,
};
use c6_core::{BuildingKind, ImprovementKind, ResourceKind, UnitKind};
use c6_core::{CityId, PlayerId};
use c6_rules::{AttackMode, CityState, Leader, stock_rules};

const ROME: PlayerId = PlayerId::new(0);
const CHINA: PlayerId = PlayerId::new(1);

pub(super) fn duel() -> GameState {
    // These scenarios exercise Mohenjo-Daro and Bologna bonuses. Resolve
    // two random seats explicitly, using the first city-state shuffle.
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            minors: crate::CityStateSelection {
                seats: &[None, None],
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let r = stock_rules();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
            .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        let site = lifecycle::can_found_city(r, w.state(), owner, settler).unwrap();
        lifecycle::apply_found_city(&mut w, owner, settler, site, String::new());
    }
    s
}

fn capital(s: &GameState, owner: PlayerId) -> CityId {
    s.players().get(owner).unwrap().capital
}

#[test]
fn first_builds_feed_growth_and_expansion_immediately() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (owner, building) in [
        (ROME, BuildingKind::Granary),
        (CHINA, BuildingKind::Monument),
    ] {
        let id = capital(w.state(), owner);
        let c = w.state().cities().get(id).unwrap();
        assert_eq!(c.building_plot(BuildingKind::Palace), Some(c.plot));
        assert_eq!(c.has_building(BuildingKind::Monument), owner == ROME);
        assert_eq!(economy::city_net_amenities(r, w.state(), id), 1);
        let housing = economy::city_housing(r, w.state(), id);
        let before = economy::city_yields(r, w.state(), id);
        if owner == ROME {
            w.player_mut(owner)
                .unwrap()
                .techs
                .insert(c6_core::TechKind::Pottery.index());
        }
        let item = ProductionItem::Building(building);
        economy::can_produce(r, w.state(), id, item).unwrap();
        let cost = r.building(building).cost * 100;
        economy::queue::place_order(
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
        assert_eq!(economy::settle_city_activation(&mut w, id), Some(item));
        let c = w.state().cities().get(id).unwrap();
        let after = economy::city_yields(r, w.state(), id);
        // Palace + Monument + one citizen at Prince's 8% modifier.
        // (768 + 76) + floor(844 * 8 / 100) = 911 ticks.
        assert_eq!((c.culture_stored, c.culture_fraction), (355, 55));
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
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let housing = economy::city_housing(r, w.state(), id);
    w.edit_city(id, |c| {
        c.population = (housing - 1) as u16;
        c.loyalty = 50;
    });
    let net = economy::city_net_amenities(r, w.state(), id);
    w.edit_city(id, |c| c.luxury_amenities = (3 - net) as i16);
    assert_eq!(economy::city_net_amenities(r, w.state(), id), 3);
    for turn in 1..=4 {
        let mut opening =
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), id);
        opening.food_q8 = i64::from(2 * (housing - 1) + 1) * 256;
        economy::settle_opening(&mut w, id, opening, crate::Activation::Live);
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
    opening.food_q8 = i64::from(2 * (housing - 1) + 1) * 256;
    economy::settle_opening(&mut w, id, opening, crate::Activation::Live);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(c.food_stored * 64 + i32::from(c.food_fraction), 4 * 35 * 25);
}

#[test]
fn starvation_and_large_harvests_charge_the_new_bar_in_whole_food() {
    let mut s = duel();
    let id = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assert!(economy::credit_food(&mut w, id, 1500 + 2400));
    assert_eq!(w.state().cities().get(id).unwrap().food_stored, 2400);
    w.edit_city(id, |c| c.food_stored = 100);
    assert!(economy::credit_food(&mut w, id, -200));
    assert_eq!(w.state().cities().get(id).unwrap().food_stored, 1300);
    assert!(economy::credit_food(&mut w, id, 10000));
    assert_eq!(w.state().cities().get(id).unwrap().food_stored, 2300);
}

fn capture(w: &mut WorldMut<'_>, id: CityId, owner: PlayerId) {
    let r = stock_rules();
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
    let unit = spawn_unit(w, owner, UnitKind::Warrior, from, None);
    w.edit_city(id, |c| c.hp = 1);
    let rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(w);
    let plan = combat::prepare_unit_attack(
        crate::World::from_parts(r, w.state(), &rt),
        owner,
        unit,
        AttackMode::Melee,
        plot,
    )
    .unwrap();
    assert_eq!(combat::apply_unit_attack(w, plan).city_captured, Some(id));
    if w.state().pending_capture().is_some() {
        lifecycle::ownership::resolve(w, id, CaptureDisposition::Keep);
    }
}

#[test]
fn capture_moves_palace_and_recapture_rebuilds_the_city_without_duplicating_it() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    let settler = spawn_unit(&mut w, CHINA, UnitKind::Settler, site, None);
    lifecycle::can_found_city(r, w.state(), CHINA, settler).unwrap();
    let next = lifecycle::apply_found_city(&mut w, CHINA, settler, site, String::new());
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
    assert_eq!(successor.building_plot(BuildingKind::Palace), Some(site));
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
    assert!(!c.has_building(BuildingKind::Palace));
    let loyalty = |s: &GameState| {
        diplomacy::loyalty::loyalty_per_turn_q8(
            crate::World::from_parts(r, s, &SimRuntime::rebuild(s)),
            id,
        )
    };
    let with = loyalty(w.state());
    w.edit_city(id, |c| c.occupied = false);
    assert_eq!(with - loyalty(w.state()), 8 * 256);
    w.edit_city(id, |c| c.occupied = true);
    let mut sim = Simulator::from_snapshot(w.state().clone());
    sim.finish_activation(ROME);
    assert_eq!(sim.state().cities().get(id).unwrap().hp, 100);
    let outgoing = sim.state().turn();
    // Owning both capitals ends this Duel before round-end recovery.
    sim.execute(ROME, crate::Command::OneMoreTurn).unwrap();
    for _ in 0..sim.state().players().len() {
        if sim.state().turn() != outgoing {
            break;
        }
        sim.finish_activation(sim.state().active_player());
    }
    assert_eq!(sim.state().cities().get(id).unwrap().hp, 120);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    let occupied_on = w.state().turn();
    w.set_turn(occupied_on + 1);
    capture(&mut w, id, CHINA);
    assert!(w.state().pending_capture().is_none());
    assert_eq!(
        w.state().players().get(CHINA).unwrap().city_captured_turn,
        Some(occupied_on)
    );
    let c = w.state().cities().get(id).unwrap();
    assert!(!c.occupied && !c.has_building(BuildingKind::Palace));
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
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, ROME);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_governors(ROME, |gov, posts| {
        posts[Magnus as usize] = id;
        gov.earned[Magnus as usize] = 1 | SurplusLogistics.bit();
        gov.sites.push((Magnus, id, 5));
    });
    w.edit_city(id, |c| {
        c.weariness_amenities = 2;
        c.loyalty = 75;
    });
    let mut opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), id);
    assert_eq!(opening.amenities, -1);
    opening.food_q8 = 4 * 256;
    economy::settle_opening(&mut w, id, opening, crate::Activation::Live);
    let c = w.state().cities().get(id).unwrap();
    // (+51 Surplus Logistics -38 displeased +256) * 3/4 = 201 ticks.
    assert_eq!(
        c.food_stored * 64 + i32::from(c.food_fraction),
        2 * 201 * 25
    );
    w.unassign_governor(ROME, id);
    let ticks = |s: &GameState| economy::other_growth_q8(r, s, s.cities().get(id).unwrap());
    assert_eq!(ticks(w.state()), -1);
    w.unassign_governor(ROME, id);
    assert_eq!(ticks(w.state()), -1);
}

#[test]
fn warrior_trained_by_harvest_waits_until_next_turn() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let item = ProductionItem::Unit(UnitKind::Warrior);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item,
            cost: 4000,
            progress: 3900,
            fraction: 0,
        });
    });
    let before = w.state().players().get(CHINA).unwrap().units.clone();
    assert_eq!(economy::credit_production(&mut w, city, 100), Some(item));
    let warrior = w
        .state()
        .units()
        .iter()
        .find(|(id, u)| u.owner == CHINA && u.kind == UnitKind::Warrior && !before.contains(id))
        .unwrap()
        .1;
    assert!(warrior.movement.is_zero());
    assert!(!warrior.movement_start.is_zero());
}

#[test]
fn production_receipt_precedes_completion_and_preserves_uncapped_credit() {
    let mut s = duel();
    let city = capital(&s, CHINA);
    let item = ProductionItem::Building(BuildingKind::Monument);
    let mut context = crate::SimRuntime::setup();
    s.world_mut(&mut context).edit_city(city, |c| {
        c.queue.push(ProductionOrder {
            item,
            cost: 6000,
            progress: 5900,
            fraction: 0,
        });
        c.production_overflow = 200;
    });
    let mut sim = Simulator::from_snapshot(s);
    sim.runtime_mut().trace = Some(vec![]);
    let mut events = vec![];
    sim.finish_activation(ROME);
    events.extend(sim.runtime_mut().take_trace());
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.has_building(BuildingKind::Monument));
    // The previous overflow is credited but cannot overflow a second time.
    let added = (i64::from(c.production_overflow) + 300) * 64 + i64::from(c.overflow_fraction);
    let receipt = crate::Observation::ProductionCredited {
        city,
        item,
        added,
        progress: 5900 * 64 + added,
        cost_hundredths: 6000,
    };
    let done = crate::Observation::ProductionCompleted { city, item };
    let positions = [receipt, done].map(|event| events.iter().position(|e| *e == event).unwrap());
    assert!(positions[0] < positions[1]);
}

#[test]
fn activation_refreshes_luxuries_before_production_and_growth() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let item = ProductionItem::Building(BuildingKind::Monument);
    economy::queue::place_order(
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
    w.player_mut(CHINA).unwrap().free_luxuries =
        vec![(ResourceKind::Jeans, 1), (ResourceKind::Toys, 1)];
    let before = economy::city_yields(r, w.state(), id);
    let mut sim = Simulator::from_snapshot(s);
    sim.finish_activation(ROME);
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
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let culture = economy::city_yields(r, w.state(), id).culture;
    w.edit_city(id, |c| {
        c.project_yields_q8[c6_rules::ProjectYield::Culture as usize] = 10 * 256
    });
    assert!(economy::city_yields(r, w.state(), id).culture >= culture + 1000);
    let mut sim = Simulator::from_snapshot(s);
    sim.finish_activation(ROME);
    let c = sim.state().cities().get(id).unwrap();
    assert_eq!(
        (c.culture_border_count, c.culture_stored, c.culture_fraction),
        (0, 139, 54)
    );
    assert_eq!(c.project_yields_q8, [0; 4]);
}

#[test]
fn qin_garrison_and_roman_siege_equipment_share_preview_and_live_damage() {
    let r = stock_rules();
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
    for (support, bypass, percent) in [
        (UnitKind::BatteringRam, false, 100),
        (UnitKind::SiegeTower, true, 15),
    ] {
        let mut s = start.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_war(ROME, CHINA, true);
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::Building(BuildingKind::AncientWalls),
        );
        let guard = spawn_unit(&mut w, CHINA, UnitKind::Swordsman, plot, None);
        w.edit_unit(guard, |u| u.hp = 50);
        let soldier = spawn_unit(&mut w, ROME, UnitKind::Warrior, from, None);
        let equipment = spawn_unit(&mut w, ROME, support, from, None);
        let rt = SimRuntime::rebuild(w.state());
        visibility::refresh_all(&mut w);
        let (defense, bonus) =
            combat::city_defense_profile(crate::World::from_parts(r, w.state(), &rt), city)
                .unwrap();
        assert_eq!(defense, 30 + bonus);
        let shot = combat::strikes::Site::City(city);
        assert!(
            combat::strikes::prepare(
                crate::World::from_parts(r, w.state(), &rt),
                CHINA,
                shot,
                equipment
            )
            .is_err()
        );
        assert!(
            combat::strikes::prepare(
                crate::World::from_parts(r, w.state(), &rt),
                CHINA,
                shot,
                soldier
            )
            .is_ok()
        );
        let plan = combat::prepare_unit_attack(
            crate::World::from_parts(r, w.state(), &rt),
            ROME,
            soldier,
            AttackMode::Melee,
            plot,
        )
        .unwrap();
        let f = combat::forecast_attack(crate::World::from_parts(r, w.state(), &rt), plan);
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
        let outcome = combat::apply_unit_attack(&mut w, plan);
        assert_eq!((outcome.defender_damage, outcome.wall_damage), (hp, wall));
        assert_eq!(w.state().units().get(guard).unwrap().hp, 50);
        assert_eq!(w.state().units().get(soldier).unwrap().plot, from);
        assert_eq!(w.state().rng().gameplay, rng);
    }
}

#[test]
fn border_meter_keeps_the_last_tick_through_resume_and_uses_the_preview_once() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Qin has 358 ticks of culture. Start 359 ticks short so a forecast
    // based on 1.40 culture would incorrectly predict a one-turn claim.
    let remaining = 359 * 25;
    w.edit_city(id, |c| {
        c.culture_stored = (64000 - remaining) / 64;
        c.culture_fraction = ((64000 - remaining) % 64) as u8;
    });
    let mut rng = w.state().rng().gameplay;
    assert_eq!(economy::border_turns(r, w.state(), id), Some(2));
    assert_eq!(w.state().rng().gameplay, rng);
    economy::settle_city_activation(&mut w, id);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!((c.culture_stored, c.culture_fraction), (999, 39));
    let next = c.next_culture_plot.unwrap();
    rng.below(1);
    assert_eq!(w.state().rng().gameplay, rng);
    let mut resumed: GameState =
        serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    let mut w = resumed.world_mut(&mut context);
    assert_eq!(economy::border_turns(r, w.state(), id), Some(1));
    economy::settle_city_activation(&mut w, id);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(w.state().board().city_owner(next), Some(id));
    assert_eq!(c.culture_border_count, 1);
    assert_eq!((c.culture_stored, c.culture_fraction), (139, 29));
    rng.below(1);
    assert_eq!(w.state().rng().gameplay, rng);
}

#[test]
fn transfer_places_the_recipient_ring_before_restoring_outer_purchases() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let rome = capital(&s, ROME);
    let minor = capital(&s, PlayerId::new(2));
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let c = w.state().cities().get(id).unwrap();
    let center = c.plot;
    let ring = c.territory.clone();
    let outer = w
        .state()
        .board()
        .geometry()
        .neighborhood(center, 4)
        .find(|&p| {
            w.state().board().geometry().distance(center, p) == 4
                && w.state().board().owner(p).is_none()
        })
        .unwrap();
    w.transfer_territory(id, outer);
    w.transfer_territory(rome, ring[1]);
    w.transfer_territory(minor, ring[2]);
    let wall = r
        .improvements
        .iter()
        .find(|d| d.build_on_frontier)
        .unwrap()
        .kind;
    w.set_improvement(ring[3], wall);
    w.set_improvement(outer, ImprovementKind::Mine);
    w.set_improvement_pillaged(outer, true);
    w.edit_city(id, |c| c.culture_fraction = 51);
    let calls = w.state().rng().gameplay.call_count();
    lifecycle::ownership::transfer(&mut w, id, ROME, 100);
    let b = w.state().board();
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(w.state().rng().gameplay.call_count(), calls + 1);
    assert_eq!(b.city_owner(ring[1]), Some(id));
    assert_eq!(b.city_owner(ring[2]), Some(minor));
    assert_eq!(b.improvement(ring[3]), None);
    assert_eq!(b.improvement_owner(outer), Some(ROME));
    assert!(b.is_improvement_pillaged(outer));
    assert_eq!(
        (c.plots_acquired, c.territory.len(), c.culture_fraction),
        (6, 8, 0)
    );
    assert!(c.territory.iter().all(|&p| b.city_owner(p) == Some(id)));
    assert!(
        !economy::citizens::managed_plots(r, w.state(), ROME, id)
            .unwrap()
            .iter()
            .any(|job| job.plot == outer)
    );
    assert!(
        !w.state()
            .cities()
            .get(rome)
            .unwrap()
            .territory
            .contains(&ring[1])
    );
}

#[test]
fn religious_settlements_applies_after_city_rate_but_not_to_the_meter() {
    let r = stock_rules();
    let mut s = duel();
    let id = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(CHINA).unwrap().pantheon = Some(c6_core::BeliefId::ReligiousSettlements);
    // 384 ticks short, 358 base, 411 with the 15% bonus.
    w.edit_city(id, |c| c.culture_stored = 850);
    assert_eq!(economy::border_turns(r, w.state(), id), Some(2));
    economy::settle_city_activation(&mut w, id);
    let c = w.state().cities().get(id).unwrap();
    assert_eq!(
        (c.culture_border_count, c.culture_stored, c.culture_fraction),
        (1, 10, 35)
    );
}

#[test]
fn settlement_clears_the_center_without_harvesting_and_annexes_in_ring_order() {
    use c6_rules::Feature;
    let r = stock_rules();
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        crate::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let unit = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == ROME && u.kind == UnitKind::Settler)
        .unwrap()
        .0;
    let site = lifecycle::can_found_city(r, w.state(), ROME, unit).unwrap();
    w.set_feature(site, Feature::Woods);
    w.set_resource(site, ResourceKind::Wheat);
    w.set_improvement_by(site, ImprovementKind::LumberMill, Some(ROME));
    let ring: Vec<_> = w.state().board().geometry().neighborhood(site, 1).collect();
    let city = lifecycle::apply_found_city(&mut w, ROME, unit, site, String::new());
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.territory, ring);
    assert_eq!(c.production_overflow, 0);
    assert_eq!(w.state().board().feature(site), Feature::None);
    assert_eq!(w.state().board().improvement(site), None);
    assert_eq!(w.state().board().resource(site), Some(ResourceKind::Wheat));
}

mod allegiance;

mod concerts;
mod espionage;
mod replacement;
mod succession;
mod tourism;
mod transferred_repairs;

mod income;

mod climate_duel;
mod trade_routes;

mod artifact_sites;
mod boost_chains;
mod canals;
mod civvis_queue;
mod civvis_upgrade;
mod harvest;
mod military_engineering;
mod training_sites;
mod war_recovery;

mod contacts;
mod opinions;
mod patronage;
mod pledges;
mod regional_power;
mod turn_review;
