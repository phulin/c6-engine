//! City::Manager::CreateUnit, CanTrain and the separate purchase check.
use super::*;
use crate::state::{ProductionItem::Unit, air::Base};
use crate::{CityOrder, Command, MovementOrder};
use c6_core::EntityId;
use c6_core::{BuildingKind, ResourceKind, TechKind};
use c6_core::{DistrictId, DistrictKind, PlotId, UnitId, UnitKind};
use c6_rules::{
    DistrictRole, Feature, GovernorKind, GovernorPromotion, Terrain, UnitClass, training::Training,
};

fn checkpoint(mut s: GameState) -> Simulator {
    visibility::refresh_all(&mut s.world_mut(&mut crate::SimRuntime::setup()));
    let bytes = serde_json::to_vec(&s).unwrap();
    Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap())
}

fn stage(kind: DistrictKind) -> (GameState, CityId, PlotId, PlotId, DistrictId) {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let center = s.cities().get(city).unwrap().plot;
    let site = PlotId::new(center.index() as u32 + 2);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_gold(ROME, 1_000_000);
    w.claim_plot_for_city(city, site);
    let terrain = if r.district(kind).role == DistrictRole::Harbor {
        Terrain::Coast
    } else {
        Terrain::Grassland
    };
    w.set_terrain(site, terrain, false);
    w.set_feature(site, Feature::None);
    economy::complete_item(&mut w, city, ProductionItem::District { kind, plot: site });
    let id = w.state().board().district(site).unwrap();
    (s, city, center, site, id)
}

fn buy(city: CityId, kind: UnitKind) -> Command {
    Command::City(CityOrder::Purchase {
        currency: crate::economy::Currency::Gold,
        city,
        item: Unit(kind),
    })
}
fn train(city: CityId, kind: UnitKind) -> Command {
    Command::City(CityOrder::Produce {
        placement: crate::state::QueuePlacement::Replace(0),
        city,
        item: Unit(kind),
    })
}
fn last(s: &GameState, who: PlayerId) -> UnitId {
    *s.players().get(who).unwrap().units.last().unwrap()
}
fn credit(sim: &mut Simulator, city: CityId, n: i32) -> Option<ProductionItem> {
    let mut w = sim.world_mut();
    let result = economy::credit_production(&mut w, city, n);
    *sim = checkpoint(sim.snapshot());
    result
}

#[test]
fn tied_garrisons_use_arrival_order_before_and_after_reload() {
    let (mut state, city, center, site, _) = stage(DistrictKind::Encampment);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let older = spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
    let first = spawn_unit(&mut w, ROME, UnitKind::Warrior, site, None);
    w.move_unit(older, site);

    let check = |state: &GameState| {
        let c = state.cities().get(city).unwrap();
        let defender = economy::garrisons(state, c)
            .find(|u| u.plot == site)
            .unwrap();
        assert_eq!(defender.id, first);
    };
    check(&state);
    check(checkpoint(state).state());
}

#[test]
fn full_encampment_and_center_block_payment_but_completion_stacks_at_the_camp() {
    let (mut s, city, center, site, _) = stage(DistrictKind::Encampment);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_city_building(city, BuildingKind::Barracks);
    w.set_governor_titles(ROME, 3);
    w.appoint_governor(ROME, GovernorKind::Victor);
    w.assign_governor(ROME, GovernorKind::Victor, city);
    w.promote_governor(ROME, GovernorPromotion::GarrisonCommander);
    w.promote_governor(ROME, GovernorPromotion::Embrasure);
    for _ in 0..5 {
        w.advance_governors(ROME);
    }
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, UnitKind::Warrior)).unwrap();
    for plot in [site, center] {
        sim.execute(ROME, buy(city, UnitKind::Warrior)).unwrap();
        let id = last(sim.state(), ROME);
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(u.plot, plot);
        assert!(u.can_promote() && u.movement.is_zero());
        assert!(sim.state().unit_grants(id).training.has(Training::Barracks));
    }
    let prior = last(sim.state(), ROME);
    let before = sim.snapshot();
    assert!(sim.execute(ROME, buy(city, UnitKind::Warrior)).is_err());
    assert_eq!(sim.state(), &before);
    let mut s = before;
    s.world_mut(&mut context)
        .pillage_building(city, BuildingKind::Barracks);
    let mut sim = checkpoint(s);
    assert_eq!(credit(&mut sim, city, 10000), Some(Unit(UnitKind::Warrior)));
    let u = last(sim.state(), ROME);
    assert_eq!(sim.state().units().get(u).unwrap().plot, site);
    assert!(sim.state().units().get(u).unwrap().can_promote());
    assert_eq!(sim.state().unit_grants(u).training.xp_bonus(), 0);
    assert_eq!(sim.state().unit_grants(prior).training.xp_bonus(), 25);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    assert!(economy::construction::grant_in_city(
        &mut w,
        city,
        UnitKind::Slinger
    ));
    let id = last(w.state(), ROME);
    assert_eq!(w.state().units().get(id).unwrap().plot, site);
    assert!(w.state().units().get(id).unwrap().can_promote());
}

#[test]
fn city_state_civilians_share_the_center_until_the_separate_disperse_command() {
    let mut s = duel();
    let actor = PlayerId::new(3);
    let city = capital(&s, actor);
    let center = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(actor);
    let first = spawn_unit(&mut w, actor, UnitKind::Builder, center, None);
    let mut sim = checkpoint(s);
    sim.execute(actor, train(city, UnitKind::Builder)).unwrap();
    assert_eq!(credit(&mut sim, city, 10000), Some(Unit(UnitKind::Builder)));
    let second = last(sim.state(), actor);
    assert_ne!(first, second);
    for id in [first, second] {
        assert_eq!(sim.state().units().get(id).unwrap().plot, center);
    }
    sim.execute(actor, Command::Movement(MovementOrder::DisperseStacks))
        .unwrap();
    assert_ne!(sim.state().units().get(first).unwrap().plot, center);
    assert_eq!(sim.state().units().get(second).unwrap().plot, center);
}

#[test]
fn inland_harbor_rechecks_each_credit_and_the_center_does_not_receive_the_ship() {
    let (mut s, city, center, site, port) = stage(DistrictKind::Harbor);
    // Isolate the Harbor by draining Rome's adjacent water.
    for p in s
        .board()
        .geometry()
        .neighbors_raw(center)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if s.board().terrain(p).is_water() {
            let mut context = crate::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            w.set_feature(p, Feature::None);
            w.set_terrain(p, Terrain::Grassland, false);
        }
    }
    assert!(!s.board().center_sea_access(center));
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.grant_tech(ROME, TechKind::Sailing);
    w.add_city_building(city, BuildingKind::Lighthouse);
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, UnitKind::Galley)).unwrap();
    assert_eq!(credit(&mut sim, city, 321), None);
    let invested = sim.state().cities().get(city).unwrap().queue[0].progress;
    for cause in 0..3 {
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut context);
        match cause {
            0 => w.set_district_pillaged(port, true),
            1 => {
                w.set_fallout(site, 3);
                // The naval contamination gate requires fallout at both sites.
                let mut clean_center = checkpoint(w.state().clone());
                clean_center
                    .validate(ROME, &buy(city, UnitKind::Galley))
                    .unwrap();
                assert_eq!(
                    credit(&mut clean_center, city, 20000),
                    Some(Unit(UnitKind::Galley))
                );
                w.set_fallout(center, 3);
            }
            _ => {
                w.set_war(ROME, CHINA, true);
                spawn_unit(&mut w, CHINA, UnitKind::Galley, site, None);
            }
        }
        let mut blocked = checkpoint(s);
        assert!(
            blocked
                .validate(ROME, &buy(city, UnitKind::Galley))
                .is_err()
        );
        assert_eq!(credit(&mut blocked, city, 20000), None);
        let c = blocked.state().cities().get(city).unwrap();
        assert!(c.queue.is_empty());
        assert_eq!(c.suspended[0].progress, invested);
    }
    sim.execute(ROME, buy(city, UnitKind::Galley)).unwrap();
    // Gold::CanPlaceAtLocation admits the empty city slot because
    // HasDistrictOfMilitaryDomain is true, but the center is inland.
    sim.execute(ROME, buy(city, UnitKind::Galley)).unwrap();
    assert_eq!(credit(&mut sim, city, 20000), Some(Unit(UnitKind::Galley)));
    let ships: Vec<_> = sim
        .state()
        .units()
        .iter()
        .filter(|(_, u)| u.kind == UnitKind::Galley && u.owner == ROME)
        .collect();
    assert_eq!(ships.len(), 3);
    for (id, u) in ships {
        assert_eq!(u.plot, site);
        assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), 25);
    }
}

#[test]
fn mandatory_aerodrome_is_checked_again_at_completion_and_only_intact_buildings_train() {
    let r = stock_rules();
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Aerodrome)
        .unwrap()
        .kind;
    let (mut s, city, _, site, base) = stage(kind);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.grant_tech(ROME, r.unit(UnitKind::Fighter).prereq_tech.unwrap());
    w.set_strategic_stock(ROME, ResourceKind::Aluminum, 10);
    let building = |t| {
        r.buildings
            .iter()
            .find(|b| b.training == Some(t))
            .unwrap()
            .kind
    };
    w.add_city_building(city, building(Training::Hangar));
    w.add_city_building(city, building(Training::Airport));
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, UnitKind::Fighter)).unwrap();
    credit(&mut sim, city, 500);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_fallout(site, 2);
    assert_eq!(
        combat::air::production_base(w.state(), city),
        Some((
            Base::Center(city),
            w.state().cities().get(city).unwrap().plot
        ))
    );
    let mut blocked = checkpoint(s);
    assert!(
        blocked
            .validate(ROME, &buy(city, UnitKind::Fighter))
            .is_err()
    );
    assert_eq!(credit(&mut blocked, city, 100000), None);
    assert!(blocked.state().flights().is_empty());
    let mut s = sim.snapshot();
    s.world_mut(&mut context)
        .pillage_building(city, building(Training::Airport));
    let mut sim = checkpoint(s);
    assert_eq!(
        credit(&mut sim, city, 100000),
        Some(Unit(UnitKind::Fighter))
    );
    let id = last(sim.state(), ROME);
    assert_eq!(sim.state().flight(id).unwrap().base, Base::Aerodrome(base));
    assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), 25);
}

#[test]
fn center_fallout_gates_faith_only_civilians_and_build_charges_bypass_contamination() {
    let r = stock_rules();
    let (mut s, city, center, site, _) = stage(DistrictKind::Encampment);
    let band = r
        .units
        .iter()
        .find(|d| d.promotion_class == UnitClass::RockBand)
        .unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.grant_civic(ROME, band.prereq_civic.unwrap());
    w.set_faith(ROME, 200000);
    w.set_fallout(center, 2);
    let mut sim = checkpoint(s);
    let buy_band = Command::City(CityOrder::Purchase {
        currency: crate::economy::Currency::Faith,
        city,
        item: crate::state::ProductionItem::Unit(band.kind),
    });
    assert!(sim.validate(ROME, &buy_band).is_err());
    sim.execute(ROME, buy(city, UnitKind::Builder)).unwrap();
    assert_eq!(
        sim.state()
            .units()
            .get(last(sim.state(), ROME))
            .unwrap()
            .plot,
        center
    );
    sim.execute(ROME, buy(city, UnitKind::Warrior)).unwrap();
    assert_eq!(
        sim.state()
            .units()
            .get(last(sim.state(), ROME))
            .unwrap()
            .plot,
        site
    );
}

#[test]
fn contaminated_camp_still_passes_the_purchase_slot_check_but_not_the_spawn_check() {
    let (mut s, city, center, site, camp) = stage(DistrictKind::Encampment);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_city_building(city, BuildingKind::Barracks);
    spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
    w.set_fallout(site, 1);
    let mut damaged = s.clone();
    damaged
        .world_mut(&mut context)
        .set_district_pillaged(camp, true);
    let sim = checkpoint(damaged);
    assert!(sim.validate(ROME, &buy(city, UnitKind::Slinger)).is_err());
    let mut sim = checkpoint(s);
    sim.execute(ROME, buy(city, UnitKind::Slinger)).unwrap();
    let id = last(sim.state(), ROME);
    assert_eq!(sim.state().units().get(id).unwrap().plot, center);
    assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), 25);
}

#[test]
fn friendly_support_can_share_a_camp_but_two_enemy_garrisons_block_training() {
    let (mut s, city, center, site, _) = stage(DistrictKind::Encampment);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    spawn_unit(&mut w, ROME, UnitKind::BatteringRam, site, None);
    assert!(economy::construction::grant_in_city(
        &mut w,
        city,
        UnitKind::Warrior
    ));
    let guard = last(w.state(), ROME);
    assert_eq!(w.state().units().get(guard).unwrap().plot, site);
    w.set_war(ROME, CHINA, true);
    w.transfer_unit(guard, CHINA);
    economy::can_produce(w.state(), city, Unit(UnitKind::Slinger)).unwrap();
    spawn_unit(&mut w, CHINA, UnitKind::Warrior, center, None);
    assert_eq!(
        economy::can_produce(w.state(), city, Unit(UnitKind::Slinger)),
        Err("training district unavailable")
    );
}

// Standard 166889 and 166917. Both Horsemen start on the same city
// center and can receive separate orders on their first turn.
#[test]
fn scythia_trains_two_light_cavalry_for_one_payment() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let center = s.cities().get(city).unwrap().plot;
    let saka = r
        .units
        .iter()
        .find(|d| d.key == "scythian_horse_archer")
        .unwrap()
        .kind;
    let copies = |s: &GameState| {
        [
            UnitKind::Horseman,
            saka,
            UnitKind::HeavyChariot,
            UnitKind::Archer,
            UnitKind::Galley,
        ]
        .map(|k| economy::trained_copies(s, city, k))
    };
    assert_eq!(copies(&s), [1; 5]);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_leader(ROME, Some(Leader::Tomyris));
    w.grant_tech(ROME, TechKind::HorsebackRiding);
    w.set_strategic_stock(ROME, ResourceKind::Horses, 20);
    assert_eq!(copies(&s), [2, 2, 1, 1, 1]);
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, UnitKind::Horseman)).unwrap();
    assert_eq!(
        credit(&mut sim, city, 20000),
        Some(Unit(UnitKind::Horseman))
    );
    let s = sim.state();
    let owner = s.players().get(ROME).unwrap();
    assert_eq!(owner.strategic_amount(ResourceKind::Horses), 0);
    let plots: Vec<_> = owner
        .units
        .iter()
        .map(|&id| s.units().get(id).unwrap())
        .filter(|u| u.kind == UnitKind::Horseman)
        .map(|u| u.plot)
        .collect();
    assert_eq!(plots, [center, center]);
}

#[test]
fn arsenal_records_both_copies_and_reevaluates_the_coastal_center() {
    let r = stock_rules();
    let (mut s, city, center, site, _) = stage(DistrictKind::Harbor);
    let arsenal = r
        .wonders
        .iter()
        .find(|d| d.key == "venetian_arsenal")
        .unwrap()
        .kind;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let coast = PlotId::new(center.index() as u32 + 1);
    w.set_terrain(coast, Terrain::Coast, false);
    w.set_feature(coast, Feature::None);
    w.complete_wonder(arsenal, city, coast);
    w.add_city_building(city, BuildingKind::Lighthouse);
    w.grant_tech(ROME, TechKind::Sailing);
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, UnitKind::Galley)).unwrap();
    assert_eq!(credit(&mut sim, city, 20000), Some(Unit(UnitKind::Galley)));
    let s = sim.state();
    let owner = s.players().get(ROME).unwrap();
    assert_eq!(owner.unit_built_count(UnitKind::Galley), 2);
    let mut ships = owner
        .units
        .iter()
        .copied()
        .filter(|&id| s.units().get(id).unwrap().kind == UnitKind::Galley);
    for plot in [site, center] {
        let id = ships.next().unwrap();
        assert_eq!(s.units().get(id).unwrap().plot, plot);
        assert!(s.unit_grants(id).training.has(Training::Lighthouse));
    }
}

#[test]
fn prince_training_tracks_each_experience_adjustment_and_waits_for_activation() {
    let (mut s, city, _, _, _) = stage(DistrictKind::Encampment);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.add_city_building(city, BuildingKind::Barracks);
    w.set_government(ROME, c6_core::GovernmentKind::Oligarchy);
    assert!(economy::construction::grant_in_city(
        &mut w,
        city,
        UnitKind::Warrior
    ));
    let id = last(w.state(), ROME);
    w.set_unit_hp(id, 55);
    // 1% carried by Upgrade, 10% Prince, 20% Oligarchy, 25% Barracks.
    // Aggregating the percentages before Q8 conversion gives 399 instead.
    w.set_unit_experience_percent(id, 1);
    let sim = checkpoint(s);
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(
        crate::progression::experience::multiplier_q8(sim.state(), u, false),
        256 + 2 + 25 + 51 + 64
    );
    assert!(!u.eligible_to_heal);
    assert_eq!(crate::movement::orders::recovery(sim.state(), u), 0);
}

#[test]
fn aerodrome_grants_stack_but_orders_need_a_vacant_slot_after_each_change() {
    let r = stock_rules();
    let hangar = r
        .buildings
        .iter()
        .find(|b| b.training == Some(Training::Hangar))
        .unwrap();
    let airport = r
        .buildings
        .iter()
        .find(|b| b.training == Some(Training::Airport))
        .unwrap();
    let (mut s, city, _, _, field) = stage(hangar.district);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.grant_tech(ROME, hangar.prereq_tech.unwrap());
    w.grant_tech(ROME, airport.prereq_tech.unwrap());
    w.set_gold(ROME, 2_000_000);
    w.set_strategic_stock(ROME, ResourceKind::Aluminum, 12);
    let capacity = |s: &GameState| combat::air::aerodrome_capacity(s, city).unwrap();
    let mut sim = checkpoint(s);
    for used in 0..2 {
        assert_eq!(capacity(sim.state()), (used, 2));
        sim.execute(ROME, buy(city, UnitKind::Fighter)).unwrap();
    }
    assert!(sim.validate(ROME, &train(city, UnitKind::Fighter)).is_err());
    assert!(sim.validate(ROME, &buy(city, UnitKind::Fighter)).is_err());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    assert!(economy::construction::grant_in_city(
        &mut w,
        city,
        UnitKind::Fighter
    ));
    let free = last(w.state(), ROME);
    assert_eq!(w.state().flight(free).unwrap().base, Base::Aerodrome(field));
    assert_eq!(capacity(w.state()), (3, 2));
    w.add_city_building(city, hangar.kind);
    assert_eq!(capacity(w.state()), (3, 3));
    w.add_city_building(city, airport.kind);
    let mut sim = checkpoint(s);
    assert_eq!(capacity(sim.state()), (3, 4));
    sim.execute(ROME, buy(city, UnitKind::Fighter)).unwrap();
    let trained = last(sim.state(), ROME);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.pillage_building(city, airport.kind);
    assert_eq!(capacity(w.state()), (4, 4));
    w.grant_extra_air_slot(Some(field));
    let mut sim = checkpoint(s);
    assert_eq!(capacity(sim.state()), (4, 5));
    sim.execute(ROME, buy(city, UnitKind::Fighter)).unwrap();
    let partial = last(sim.state(), ROME);
    assert_eq!(sim.state().unit_grants(partial).training.xp_bonus(), 25);
    assert!(sim.validate(ROME, &buy(city, UnitKind::Fighter)).is_err());
    let item = ProductionItem::RepairBuilding(airport.kind);
    sim.execute(
        ROME,
        Command::City(CityOrder::Produce {
            placement: crate::state::QueuePlacement::Replace(0),
            city,
            item,
        }),
    )
    .unwrap();
    assert_eq!(credit(&mut sim, city, 100000), Some(item));
    assert_eq!(capacity(sim.state()), (5, 6));
    assert_eq!(sim.state().unit_grants(trained).training.xp_bonus(), 75);
    assert_eq!(sim.state().unit_grants(free).training.xp_bonus(), 0);
    sim.execute(ROME, buy(city, UnitKind::Fighter)).unwrap();
    assert_eq!(capacity(sim.state()), (6, 6));
}

#[test]
fn zeus_grants_receive_training_once_and_ongoing_production_tracks_damage() {
    let r = stock_rules();
    let (mut s, city, center, _, _) = stage(DistrictKind::Encampment);
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "statue_of_zeus")
        .unwrap()
        .kind;
    let plot = PlotId::new(center.index() as u32 + 1);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.claim_plot_for_city(city, plot);
    w.set_terrain(plot, Terrain::Grassland, false);
    w.set_feature(plot, Feature::None);
    w.add_city_building(city, BuildingKind::Barracks);
    w.grant_tech(ROME, r.unit(UnitKind::Spearman).prereq_tech.unwrap());
    economy::complete_item(&mut w, city, ProductionItem::Wonder { kind, plot });
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, UnitKind::Spearman)).unwrap();
    for (damaged, expected) in [(false, 1500), (true, 2500), (false, 4000)] {
        let mut s = sim.snapshot();
        economy::wonders::set_damage(&mut s.world_mut(&mut context), plot, damaged);
        sim = checkpoint(s);
        assert_eq!(credit(&mut sim, city, 1000), None);
        assert_eq!(
            sim.state().cities().get(city).unwrap().queue[0].progress,
            expected
        );
        for (unit, count, bonus) in [
            (UnitKind::Archer, 3, 25),
            (UnitKind::BatteringRam, 1, 0),
            (UnitKind::Spearman, 3, 25),
        ] {
            let mut seen = 0;
            for (id, u) in sim.state().units().iter() {
                if u.owner == ROME && u.kind == unit {
                    seen += 1;
                    assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), bonus);
                }
            }
            assert_eq!(seen, count);
        }
    }
}

#[test]
fn hangar_repairs_grant_permanent_slots_until_transfer_rebuilds_the_district() {
    let r = stock_rules();
    let hangar = r
        .buildings
        .iter()
        .find(|b| b.training == Some(Training::Hangar))
        .unwrap();
    let (mut state, city, _, site, _) = stage(hangar.district);
    let mut context = crate::SimRuntime::setup();
    state
        .world_mut(&mut context)
        .grant_tech(ROME, hangar.prereq_tech.unwrap());
    let mut sim = checkpoint(state);
    sim.execute(
        ROME,
        Command::City(CityOrder::Purchase {
            currency: crate::economy::Currency::Gold,
            city,
            item: ProductionItem::Building(hangar.kind),
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .building_plot(hangar.kind),
        Some(site)
    );
    let slots = |s: &GameState| combat::air::aerodrome_capacity(s, city).unwrap();
    for slots_before in 3..=5 {
        let mut state = sim.snapshot();
        state
            .world_mut(&mut context)
            .pillage_building(city, hangar.kind);
        sim = checkpoint(state);
        assert_eq!(slots(sim.state()), (0, slots_before));
        let item = ProductionItem::RepairBuilding(hangar.kind);
        sim.execute(
            ROME,
            Command::City(CityOrder::Produce {
                placement: crate::state::QueuePlacement::Replace(0),
                city,
                item,
            }),
        )
        .unwrap();
        assert_eq!(credit(&mut sim, city, 100000), Some(item));
        assert_eq!(slots(sim.state()), (0, slots_before + 1));
    }
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.pillage_building(city, hangar.kind);
    lifecycle::ownership::transfer(&mut w, city, CHINA, 100);
    let sim = checkpoint(state);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.owner, CHINA);
    assert!(c.pillaged_buildings.contains(hangar.kind.index()));
    assert_eq!(slots(sim.state()), (0, 3));
}

#[test]
fn dispersal_preserves_sentry_without_restarting_completed_fortification() {
    use crate::state::StandingOrder;

    for turns in [1, 2] {
        let mut s = duel();
        let center = s.cities().get(capital(&s, ROME)).unwrap().plot;
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_active_player(ROME);
        w.set_human_difficulty(ROME, None);
        let first = spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
        w.set_unit_standing_order(first, StandingOrder::Fortify);
        w.set_unit_fortified_turns(first, turns);
        spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
        let mut sim = checkpoint(s);
        sim.execute(ROME, Command::Movement(MovementOrder::DisperseStacks))
            .unwrap();
        let unit = sim.state().units().get(first).unwrap();
        assert_ne!(unit.plot, center);
        assert_eq!(unit.fortified_turns, 0);
        assert_eq!(unit.has_pending_operation(), turns == 1);
        assert_eq!(unit.is_waiting(), turns == 2);
    }
}

#[test]
fn major_ai_can_disperse_a_stack_but_human_players_cannot() {
    let mut s = duel();
    let center = s.cities().get(capital(&s, ROME)).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(ROME);
    let first = spawn_unit(&mut w, ROME, UnitKind::Scout, center, None);
    let second = spawn_unit(&mut w, ROME, UnitKind::Scout, center, None);
    let disperse = Command::Movement(MovementOrder::DisperseStacks);
    w.set_human_difficulty(ROME, Some(c6_rules::Difficulty::Prince));
    assert!(
        checkpoint(w.state().clone())
            .validate(ROME, &disperse)
            .is_err()
    );
    w.set_human_difficulty(ROME, None);
    let mut sim = checkpoint(s);
    sim.execute(ROME, disperse).unwrap();
    assert_ne!(sim.state().units().get(first).unwrap().plot, center);
    assert_eq!(sim.state().units().get(second).unwrap().plot, center);
}
