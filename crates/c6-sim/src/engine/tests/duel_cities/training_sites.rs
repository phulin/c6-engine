//! City::Manager::CreateUnit, CanTrain and the separate purchase check.
use super::*;
use crate::{CityOrder, Command, MovementOrder};
use c6_core::EntityId;
use c6_core::{DistrictId, DistrictKind, PlotId, UnitId, UnitKind};
use c6_rules::{
    DistrictRole, Feature, GovernorKind, GovernorPromotion, Terrain, UnitClass, training::Training,
};
use c6_state::{ProductionItem::Unit, air::Base};

fn checkpoint(mut s: GameState) -> Simulator {
    let mut rt = SimRuntime::rebuild(&s);
    visibility::refresh_all(
        stock_rules().0,
        &mut s.world_mut(&mut DeltaLog::new()),
        &mut rt,
    );
    let bytes = serde_json::to_vec(&s).unwrap();
    Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap())
        .with_runtime_verification(true)
}

fn stage(kind: DistrictKind) -> (GameState, CityId, PlotId, PlotId, DistrictId) {
    let (r, _) = stock_rules();
    let mut s = duel();
    let city = capital(&s, ROME);
    let center = s.cities().get(city).unwrap().plot;
    let site = PlotId::new(center.index() as u32 + 2);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(ROME).unwrap().set_gold(1_000_000);
    w.claim_plot_for_city(city, site);
    let terrain = if r.district(kind).role == DistrictRole::Harbor {
        Terrain::Coast
    } else {
        Terrain::Grassland
    };
    w.set_terrain(site, terrain, false);
    w.set_feature(site, Feature::None);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        city,
        ProductionItem::District { kind, plot: site },
    );
    let id = w.state().board().district(site).unwrap();
    (s, city, center, site, id)
}

fn buy(city: CityId, kind: UnitKind) -> Command {
    Command::City(CityOrder::PurchaseGold {
        city,
        item: Unit(kind),
    })
}
fn train(city: CityId, kind: UnitKind) -> Command {
    Command::City(CityOrder::SetProduction {
        city,
        item: Unit(kind),
    })
}
fn last(s: &GameState, who: PlayerId) -> UnitId {
    *s.players().get(who).unwrap().units.last().unwrap()
}
fn credit(sim: &mut Simulator, city: CityId, n: i32) -> Option<ProductionItem> {
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let result = economy::credit_production(stock_rules().0, &mut w, &sim.runtime, city, n);
    *sim = checkpoint(sim.snapshot());
    result
}

#[test]
fn full_encampment_and_center_block_payment_but_completion_stacks_at_the_camp() {
    let (r, i) = stock_rules();
    let (mut s, city, center, site, _) = stage(i.encampment);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.add_city_building(city, i.barracks);
    w.player_mut(ROME).unwrap().set_governor_titles(3);
    w.assign_governor(ROME, GovernorKind::Victor, city);
    w.promote_governor(ROME, GovernorPromotion::GarrisonCommander);
    w.promote_governor(ROME, GovernorPromotion::Embrasure);
    for _ in 0..5 {
        w.advance_governors(ROME);
    }
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, i.warrior)).unwrap();
    for plot in [site, center] {
        sim.execute(ROME, buy(city, i.warrior)).unwrap();
        let id = last(sim.state(), ROME);
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(u.plot, plot);
        assert!(u.can_promote() && u.movement.is_zero());
        assert!(sim.state().unit_grants(id).training.has(Training::Barracks));
    }
    let prior = last(sim.state(), ROME);
    let before = sim.snapshot();
    assert!(sim.execute(ROME, buy(city, i.warrior)).is_err());
    assert_eq!(sim.state(), &before);
    let mut s = before;
    s.world_mut(&mut log).pillage_building(city, i.barracks);
    let mut sim = checkpoint(s);
    assert_eq!(credit(&mut sim, city, 10000), Some(Unit(i.warrior)));
    let u = last(sim.state(), ROME);
    assert_eq!(sim.state().units().get(u).unwrap().plot, site);
    assert!(sim.state().units().get(u).unwrap().can_promote());
    assert_eq!(sim.state().unit_grants(u).training.xp_bonus(), 0);
    assert_eq!(sim.state().unit_grants(prior).training.xp_bonus(), 25);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    assert!(economy::construction::grant_in_city(
        r, &mut w, city, i.slinger
    ));
    let id = last(w.state(), ROME);
    assert_eq!(w.state().units().get(id).unwrap().plot, site);
    assert!(w.state().units().get(id).unwrap().can_promote());
}

#[test]
fn city_state_civilians_share_the_center_until_the_separate_disperse_command() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let actor = PlayerId::new(3);
    let city = capital(&s, actor);
    let center = s.cities().get(city).unwrap().plot;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_active_player(actor);
    let first = spawn_unit(r, &mut w, actor, i.builder, center, None);
    let mut sim = checkpoint(s);
    sim.execute(actor, train(city, i.builder)).unwrap();
    assert_eq!(credit(&mut sim, city, 10000), Some(Unit(i.builder)));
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
    let (r, i) = stock_rules();
    let (mut s, city, center, site, port) = stage(i.harbor);
    // Isolate the Harbor by draining Rome's adjacent water.
    for p in s
        .board()
        .geometry()
        .neighbors_raw(center)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if s.board().terrain(p).is_water() {
            let mut log = DeltaLog::new();
            let mut w = s.world_mut(&mut log);
            w.set_feature(p, Feature::None);
            w.set_terrain(p, Terrain::Grassland, false);
        }
    }
    assert!(!s.board().center_sea_access(center));
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(ROME).unwrap().insert_tech(i.sailing);
    w.add_city_building(city, i.lighthouse);
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, i.galley)).unwrap();
    assert_eq!(credit(&mut sim, city, 321), None);
    let invested = sim.state().cities().get(city).unwrap().queue[0].progress;
    for cause in 0..3 {
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut log);
        match cause {
            0 => w.edit_district(port, |d| d.pillaged = true),
            1 => w.set_fallout(site, 3),
            _ => {
                w.set_war(ROME, CHINA, true);
                spawn_unit(r, &mut w, CHINA, i.galley, site, None);
            }
        }
        let mut blocked = checkpoint(s);
        assert!(blocked.validate(ROME, &buy(city, i.galley)).is_err());
        assert_eq!(credit(&mut blocked, city, 20000), None);
        let c = blocked.state().cities().get(city).unwrap();
        assert!(c.queue.is_empty());
        assert_eq!(c.suspended[0].progress, invested);
    }
    sim.execute(ROME, buy(city, i.galley)).unwrap();
    // Gold::CanPlaceAtLocation admits the empty city slot because
    // HasDistrictOfMilitaryDomain is true, but the center is inland.
    sim.execute(ROME, buy(city, i.galley)).unwrap();
    assert_eq!(credit(&mut sim, city, 20000), Some(Unit(i.galley)));
    let ships: Vec<_> = sim
        .state()
        .units()
        .iter()
        .filter(|(_, u)| u.kind == i.galley && u.owner == ROME)
        .collect();
    assert_eq!(ships.len(), 3);
    for (id, u) in ships {
        assert_eq!(u.plot, site);
        assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), 25);
    }
}

#[test]
fn mandatory_aerodrome_is_checked_again_at_completion_and_only_intact_buildings_train() {
    let (r, i) = stock_rules();
    let kind = r
        .districts
        .iter()
        .find(|d| d.role == DistrictRole::Aerodrome)
        .unwrap()
        .kind;
    let (mut s, city, _, site, base) = stage(kind);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut p = w.player_mut(ROME).unwrap();
    p.insert_tech(r.unit(i.fighter).prereq_tech.unwrap());
    p.strategic_stock_mut()[i.aluminum.index()] = 10;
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
    sim.execute(ROME, train(city, i.fighter)).unwrap();
    credit(&mut sim, city, 500);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    w.set_fallout(site, 2);
    assert_eq!(
        combat::air::production_base(r, w.state(), city),
        Some((
            Base::Center(city),
            w.state().cities().get(city).unwrap().plot
        ))
    );
    let mut blocked = checkpoint(s);
    assert!(blocked.validate(ROME, &buy(city, i.fighter)).is_err());
    assert_eq!(credit(&mut blocked, city, 100000), None);
    assert!(blocked.state().flights().is_empty());
    let mut s = sim.snapshot();
    s.world_mut(&mut log)
        .pillage_building(city, building(Training::Airport));
    let mut sim = checkpoint(s);
    assert_eq!(credit(&mut sim, city, 100000), Some(Unit(i.fighter)));
    let id = last(sim.state(), ROME);
    assert_eq!(sim.state().flight(id).unwrap().base, Base::Aerodrome(base));
    assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), 25);
}

#[test]
fn center_fallout_gates_faith_only_civilians_and_build_charges_bypass_contamination() {
    let (r, i) = stock_rules();
    let (mut s, city, center, site, _) = stage(i.encampment);
    let band = r
        .units
        .iter()
        .find(|d| d.promotion_class == UnitClass::RockBand)
        .unwrap();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.player_mut(ROME)
        .unwrap()
        .insert_civic(band.prereq_civic.unwrap());
    w.player_mut(ROME).unwrap().set_faith(200000);
    w.set_fallout(center, 2);
    let mut sim = checkpoint(s);
    let buy_band = Command::City(CityOrder::PurchaseFaith {
        city,
        unit: band.kind,
    });
    assert!(sim.validate(ROME, &buy_band).is_err());
    sim.execute(ROME, buy(city, i.builder)).unwrap();
    assert_eq!(
        sim.state()
            .units()
            .get(last(sim.state(), ROME))
            .unwrap()
            .plot,
        center
    );
    sim.execute(ROME, buy(city, i.warrior)).unwrap();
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
    let (r, i) = stock_rules();
    let (mut s, city, center, site, camp) = stage(i.encampment);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.add_city_building(city, i.barracks);
    spawn_unit(r, &mut w, ROME, i.warrior, center, None);
    w.set_fallout(site, 1);
    let mut damaged = s.clone();
    damaged
        .world_mut(&mut log)
        .edit_district(camp, |d| d.pillaged = true);
    let sim = checkpoint(damaged);
    assert!(sim.validate(ROME, &buy(city, i.slinger)).is_err());
    let mut sim = checkpoint(s);
    sim.execute(ROME, buy(city, i.slinger)).unwrap();
    let id = last(sim.state(), ROME);
    assert_eq!(sim.state().units().get(id).unwrap().plot, center);
    assert_eq!(sim.state().unit_grants(id).training.xp_bonus(), 25);
}

#[test]
fn friendly_support_can_share_a_camp_but_two_enemy_garrisons_block_training() {
    let (r, i) = stock_rules();
    let (mut s, city, center, site, _) = stage(i.encampment);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    spawn_unit(r, &mut w, ROME, i.battering_ram, site, None);
    assert!(economy::construction::grant_in_city(
        r, &mut w, city, i.warrior
    ));
    let guard = last(w.state(), ROME);
    assert_eq!(w.state().units().get(guard).unwrap().plot, site);
    w.set_war(ROME, CHINA, true);
    w.transfer_unit(guard, CHINA);
    economy::can_produce(r, w.state(), city, Unit(i.slinger)).unwrap();
    spawn_unit(r, &mut w, CHINA, i.warrior, center, None);
    assert_eq!(
        economy::can_produce(r, w.state(), city, Unit(i.slinger)),
        Err("training district unavailable")
    );
}

#[test]
fn arsenal_records_both_copies_and_reevaluates_the_coastal_center() {
    let (r, i) = stock_rules();
    let (mut s, city, center, site, _) = stage(i.harbor);
    let arsenal = r
        .wonders
        .iter()
        .find(|d| d.key == "venetian_arsenal")
        .unwrap()
        .kind;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let coast = PlotId::new(center.index() as u32 + 1);
    w.set_terrain(coast, Terrain::Coast, false);
    w.set_feature(coast, Feature::None);
    w.complete_wonder(arsenal, city, coast);
    w.add_city_building(city, i.lighthouse);
    w.player_mut(ROME).unwrap().insert_tech(i.sailing);
    let mut sim = checkpoint(s);
    sim.execute(ROME, train(city, i.galley)).unwrap();
    assert_eq!(credit(&mut sim, city, 20000), Some(Unit(i.galley)));
    let s = sim.state();
    let owner = s.players().get(ROME).unwrap();
    assert_eq!(owner.unit_built_count(i.galley), 2);
    let mut ships = owner
        .units
        .iter()
        .copied()
        .filter(|&id| s.units().get(id).unwrap().kind == i.galley);
    for plot in [site, center] {
        let id = ships.next().unwrap();
        assert_eq!(s.units().get(id).unwrap().plot, plot);
        assert!(s.unit_grants(id).training.has(Training::Lighthouse));
    }
}

#[test]
fn prince_training_tracks_each_experience_adjustment_and_waits_for_activation() {
    let (r, i) = stock_rules();
    let (mut s, city, _, _, _) = stage(i.encampment);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.add_city_building(city, i.barracks);
    w.player_mut(ROME).unwrap().set_government(i.oligarchy);
    assert!(economy::construction::grant_in_city(
        r, &mut w, city, i.warrior
    ));
    let id = last(w.state(), ROME);
    w.edit_unit(id, |u| u.hp = 55);
    // 1% carried by Upgrade, 10% Prince, 20% Oligarchy, 25% Barracks.
    // Aggregating the percentages before Q8 conversion gives 399 instead.
    w.edit_unit_grants(id, |g| g.experience_percent = 1);
    let sim = checkpoint(s);
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(
        crate::progression::experience::multiplier_q8(r, sim.state(), u, false),
        256 + 2 + 25 + 51 + 64
    );
    assert!(!u.eligible_to_heal);
    assert_eq!(
        crate::movement::orders::recovery(r, sim.state(), sim.runtime(), u),
        0
    );
}
