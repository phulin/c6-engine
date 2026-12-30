//! Stock Duel with late infrastructure staged around the two actual capitals.
//! Orders and gameplay draws are replayed through the command boundary.
use super::*;
use crate::state::VictoryKind;
use crate::{
    CityOrder, Command, CultureOrder, MovementOrder, Observation, UnitOrder,
    progression::{concerts::*, culture::*, parks},
};
use c6_core::{BeliefId, BuildingKind, DistrictKind};
use c6_core::{PlotId, PromotionKind, StockRng, UnitId, UnitKind};
use c6_rules::UnitClass;

fn band() -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.promotion_class == UnitClass::RockBand)
        .unwrap()
        .kind
}
fn promote(unit: UnitId, promotion: PromotionKind) -> Command {
    Command::Unit(UnitOrder::PromoteUnit { unit, promotion })
}
fn promotion(key: &str) -> PromotionKind {
    stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind
}
fn card(w: &mut WorldMut<'_>, actor: PlayerId, key: &str) {
    let policy = stock_rules()
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    w.player_mut(actor)
        .unwrap()
        .active_policies_mut()
        .push(policy);
}
fn name(unit: UnitId) -> Command {
    Command::Culture(CultureOrder::NameBand {
        unit,
        name: "Roads to Rome".into(),
    })
}
fn play(unit: UnitId) -> Command {
    Command::Culture(CultureOrder::PerformConcert { unit })
}
fn ready(mut s: GameState) -> Simulator {
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    visibility::refresh_all(&mut w);
    Simulator::from_snapshot(s).with_runtime_verification(true)
}
fn replay(sim: &mut Simulator, cmd: Command) -> Vec<Observation> {
    let bytes = serde_json::to_vec(sim.state()).unwrap();
    let mut copy = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap())
        .with_runtime_verification(true);
    let events = sim.trace_decision(ROME, cmd.clone()).unwrap();
    assert_eq!(events, copy.trace_decision(ROME, cmd).unwrap());
    assert_eq!(sim.state(), copy.state());
    events
}
fn concert_at(s: &mut GameState, plot: PlotId) -> UnitId {
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(ROME, CHINA);
    w.player_mut(CHINA).unwrap().set_lifetime_culture(100_000);
    spawn_unit(&mut w, ROME, band(), plot, None)
}
fn seed(w: &mut WorldMut<'_>, bound: u32, draw: u32) {
    *w.gameplay_rng() = (0..)
        .map(StockRng::from_seed)
        .find(|&rng| {
            let mut copy = rng;
            copy.below(bound) == draw
        })
        .unwrap();
}

#[test]
fn cold_war_purchase_creates_a_choice_and_roadies_tour_the_closed_border() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, ROME);
    let host = capital(&s, CHINA);
    let buy = Command::City(CityOrder::PurchaseFaith {
        city: home,
        unit: band(),
    });
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ROME).unwrap().set_faith(130_000);
    assert!(economy::faith_purchase_cost_hundredths(r, w.state(), home, band()).is_err());
    w.player_mut(ROME)
        .unwrap()
        .civics
        .insert(r.unit(band()).prereq_civic.unwrap().index());
    w.player_mut(CHINA)
        .unwrap()
        .civics
        .insert(r.border_civic.unwrap().index());
    card(&mut w, ROME, "future_victory_culture");
    let venue = tourism::theater(&mut w, host);
    let mut sim = ready(s);
    replay(&mut sim, buy.clone());
    let p = sim.state().players().get(ROME).unwrap();
    let unit = *p.units.last().unwrap();
    assert_eq!(p.faith, 70_000);
    assert!(sim.validate(ROME, &buy).is_err());
    assert!(sim.validate(ROME, &play(unit)).is_err());
    replay(&mut sim, name(unit));
    assert!(sim.validate(ROME, &name(unit)).is_err());
    // Start the next leg on land adjacent to the theater.
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.edit_unit(unit, |u| u.movement = u.movement_start);
    let mut sim = ready(s);
    replay(&mut sim, promote(unit, promotion("roadies")));
    let mp = crate::movement::max_movement(r, sim.state(), unit);
    assert_eq!(mp, c6_core::MovementPoints::from_whole(8));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let b = w.state().board();
    let from = b
        .geometry()
        .neighborhood(venue, 1)
        .find(|&p| {
            p != venue
                && b.is_passable_land(p)
                && b.owner(p) != Some(CHINA)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    w.move_unit(unit, from);
    // Promotion spent the movement. A known adjacent venue can still be
    // evaluated, but the current command must remain unavailable.
    w.update_player_sight(ROME, |p, _, _| {
        p.discovered.remove(venue.index());
    });
    assert!(preview(r, w.state(), ROME, unit, venue).is_none());
    assert!(!nearby_activation_plots(r, w.state(), ROME, unit, 1).any(|q| q == venue));
    w.update_player_sight(ROME, |p, _, _| {
        p.discovered.insert(venue.index());
    });
    assert!(nearby_activation_plots(r, w.state(), ROME, unit, 1).any(|q| q == venue));
    assert!(!nearby_activation_plots(r, w.state(), ROME, unit, 0).any(|q| q == venue));
    assert_eq!(
        preview(r, w.state(), ROME, unit, venue)
            .unwrap()
            .base_tourism,
        250
    );
    assert!(prepare(r, w.state(), ROME, unit).is_none());
    w.edit_unit(unit, |u| {
        u.movement = mp;
        u.movement_start = mp;
    });
    let mut sim = ready(s);
    assert_eq!(
        economy::faith_purchase_cost_hundredths(r, sim.state(), home, band()),
        Ok(70_000)
    );
    assert!(!sim.state().diplomacy().has_open_borders(CHINA, ROME));
    replay(
        &mut sim,
        Command::Movement(MovementOrder::MoveUnit { unit, to: venue }),
    );
    assert_eq!(
        prepare(r, sim.state(), ROME, unit).unwrap().base_tourism,
        250
    );
    replay(&mut sim, play(unit));
    assert_eq!(sim.state().board().city_owner(venue), Some(host));
    assert!(
        sim.state()
            .cities()
            .get(host)
            .unwrap()
            .has_building(BuildingKind::Amphitheater)
    );
}

#[test]
fn all_six_rows_credit_the_band_owner_including_final_shows() {
    let r = stock_rules();
    let mut s = duel();
    let host = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let plot = tourism::theater(&mut s.world_mut(&mut context), host);
    let unit = concert_at(&mut s, plot);
    let mut w = s.world_mut(&mut context);
    w.edit_unit(unit, |u| {
        u.promotions.insert(promotion("pop").index());
        u.promotions.insert(promotion("indie").index());
        u.level = 2;
        u.xp = 45;
    });
    w.set_open_borders(CHINA, ROME, true);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Warrior, plot, None);
    assert!(crate::movement::can_escort(r, w.state(), ROME, guard, unit));
    crate::movement::change_escort(&mut w, guard, Some(unit));
    let allowance = w.state().units().get(guard).unwrap().movement;
    assert!(!w.state().units().get(guard).unwrap().has_moved);
    let mut sim = ready(s);
    replay(&mut sim, name(unit));
    let q = prepare(r, sim.state(), ROME, unit).unwrap();
    assert_eq!(q.weights, [4, 16, 36, 52, 52, 36]);
    assert_eq!(q.retirement_percent(), 50);
    let awards = [750, 250, 625, 187, 500, 187];
    assert_eq!(q.tourism_by_result(), awards);
    let gold = sim.state().players().get(ROME).unwrap().gold;
    for (i, draw) in [3, 4, 20, 56, 108, 160].into_iter().enumerate() {
        let mut s = sim.snapshot();
        seed(&mut s.world_mut(&mut context), 196, draw);
        let mut branch = ready(s);
        let events = replay(&mut branch, play(unit));
        assert!(events.contains(&crate::Observation::ConcertPerformed {
            unit,
            plot,
            stars: 6 - i as u8,
            tourism: awards[i],
            retired: i >= 4
        }));
        let s = branch.state();
        let p = s.players().get(ROME).unwrap();
        assert_eq!(p.gold - gold, i64::from(awards[i] / 4) * 100);
        assert_eq!(p.cumulative_tourism[1], i64::from(awards[i]));
        assert!(p.tourism.locations.is_empty());
        assert_eq!(s.players().get(CHINA).unwrap().cumulative_tourism[0], 0);
        assert_eq!(s.cities().get(host).unwrap().loyalty, 60);
        assert_eq!(visiting_tourists(s, ROME), i64::from(awards[i] / 400));
        assert_eq!(domestic_tourists(s, CHINA), 10 - i64::from(awards[i] / 400));
        assert_eq!(p.tourism.bands.is_empty(), i >= 4);
        let debut = p.tourism.first_concert.as_ref().unwrap();
        assert_eq!(
            (debut.unit, debut.plot, debut.turn),
            (band(), plot, s.turn())
        );
        assert_eq!(debut.city_name, s.cities().get(host).unwrap().name);
        assert!(debut.world_first);
        assert_eq!(debut.era_score, 3);
        assert!(
            s.players()
                .get(CHINA)
                .unwrap()
                .tourism
                .first_concert
                .is_none()
        );
        let escort = s.units().get(guard).unwrap();
        assert_eq!(escort.movement, allowance);
        assert_eq!(escort.has_moved, i < 4);
        assert_eq!(escort.escort.is_some(), i < 4);
        if i < 4 {
            let u = s.units().get(unit).unwrap();
            assert_eq!(u.can_promote(), i < 2);
            assert_eq!(u.promotion_choices.is_some(), i < 2);
            assert!(!u.acted_this_turn && u.has_moved && u.movement.is_zero());
            let b = &p.tourism.bands[0];
            assert_eq!(b.played, [plot]);
            assert_eq!(b.sales, [200, 150, 100, 50][i]);
            assert_eq!(b.level, 1 + i32::from(i < 2));
            assert!(!activation_plots(r, s, ROME, unit).any(|p| p == plot));
        } else {
            assert!(s.units().get(unit).is_none());
        }
        assert!(
            s.cities()
                .get(host)
                .unwrap()
                .has_building(BuildingKind::Amphitheater)
        );
    }
}

#[test]
fn martyr_uses_building_definition_before_city_order_only_for_tied_distances() {
    use crate::state::works::Venue;
    use crate::{CombatOrder, progression::works::relic_slot};
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, ROME);
    let host = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let p = PlotId::new;
    let settler = spawn_unit(&mut w, CHINA, UnitKind::Settler, p(498), None);
    let second = lifecycle::apply_found_city(&mut w, CHINA, settler, p(498), String::new());
    let basil = r
        .wonders
        .iter()
        .find(|d| d.key == "st_basils_cathedral")
        .unwrap()
        .kind;
    w.complete_wonder(basil, host, p(495));
    economy::complete_item(
        &mut w,
        second,
        ProductionItem::District {
            kind: DistrictKind::HolySite,
            plot: p(497),
        },
    );
    economy::create_building(&mut w, second, BuildingKind::Shrine);
    economy::create_building(&mut w, second, BuildingKind::Temple);
    let temple = Venue::Building(BuildingKind::Temple);
    assert_eq!(
        relic_slot(r, w.state(), CHINA, p(495)).unwrap().venue,
        Venue::Wonder(basil)
    );
    assert_eq!(
        relic_slot(r, w.state(), CHINA, p(496)).unwrap().venue,
        temple
    );
    let belief = |key: &str| r.beliefs.iter().find(|d| d.key == key).unwrap().id;
    let mut faith = |founder, holy_city, founder_belief, follower_belief| {
        w.insert_religion(crate::state::Religion {
            id: c6_core::ReligionId::NONE,
            founder,
            holy_city,
            founder_belief,
            follower_belief,
            worship: None,
            enhancer: None,
        })
    };
    let roman = faith(ROME, home, BeliefId::Tithe, BeliefId::WorkEthic);
    let chinese = faith(CHINA, host, belief("pilgrimage"), belief("reliquaries"));
    let attacker = spawn_unit(&mut w, ROME, UnitKind::Apostle, p(495), None);
    let defender = spawn_unit(&mut w, CHINA, UnitKind::Apostle, p(496), None);
    w.edit_unit(attacker, |u| {
        u.religion = Some(roman);
        u.attacks_remaining = 1;
    });
    w.edit_unit(defender, |u| {
        u.religion = Some(chinese);
        u.hp = 1;
        u.promotions.insert(promotion("martyr").index());
    });
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Theological,
            plot: p(496),
        }),
    );
    let s = sim.state();
    assert!(s.units().get(defender).is_none());
    let work = s.cities().get(second).unwrap().works[0];
    assert_eq!(
        s.relic_history(),
        &[crate::state::works::Relic {
            index: work.relic.unwrap(),
            turn: s.turn(),
            origin: CHINA,
            source: crate::state::works::RelicSource::ReligiousUnit
        }]
    );
    assert_eq!(
        (work.slot.venue, work.slot.index, work.creator),
        (temple, 0, defender)
    );
    assert_eq!(
        relic_slot(r, s, CHINA, p(496)).unwrap().venue,
        Venue::Wonder(basil)
    );
}

#[test]
fn host_censorship_blocks_a_stranded_band_even_with_open_borders() {
    let r = stock_rules();
    let mut s = duel();
    let host = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let plot = tourism::theater(&mut s.world_mut(&mut context), host);
    let unit = concert_at(&mut s, plot);
    let mut w = s.world_mut(&mut context);
    w.set_open_borders(CHINA, ROME, true);
    let broadcast = r
        .buildings
        .iter()
        .find(|d| d.key == "broadcast_center")
        .unwrap()
        .kind;
    economy::create_building(&mut w, host, broadcast);
    w.pillage_building(host, broadcast);
    let mut sim = ready(s);
    assert!(
        activation_plots(r, sim.state(), ROME, unit)
            .next()
            .is_none()
    );
    replay(&mut sim, name(unit));
    assert!(activation_plots(r, sim.state(), ROME, unit).any(|p| p == plot));
    assert_eq!(
        prepare(r, sim.state(), ROME, unit).unwrap().base_tourism,
        1000
    );
    for blocked in [true, false] {
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut context);
        if blocked {
            card(&mut w, CHINA, "music_censorship");
        } else {
            w.pillage_building(host, BuildingKind::Amphitheater);
        }
        let mut branch = ready(s);
        assert!(
            activation_plots(r, branch.state(), ROME, unit)
                .next()
                .is_none()
        );
        let before = branch.snapshot();
        assert!(branch.trace_decision(ROME, play(unit)).is_err());
        assert_eq!(branch.state(), &before);
    }
}

#[test]
fn festival_and_album_tour_earn_visitors_without_taking_host_attractions() {
    use crate::state::works::Park;
    let r = stock_rules();
    let mut s = duel();
    let host = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let wonder = PlotId::new(495);
    let north = PlotId::new(497);
    let plots = parks::site(&s, north).unwrap();
    let unit = concert_at(&mut s, north);
    let mut w = s.world_mut(&mut context);
    w.complete_wonder(c6_core::WonderKind::Pyramids, host, wonder);
    for plot in plots {
        if w.state().board().city_owner(plot) != Some(host) {
            w.transfer_territory(host, plot);
        }
        w.set_terrain(plot, c6_rules::Terrain::Grassland, false);
        w.set_feature(plot, c6_rules::Feature::Woods);
    }
    w.create_park(Park {
        founder: CHINA,
        city: host,
        plots,
    });
    w.edit_unit(unit, |u| {
        u.promotions.insert(promotion("music_festival").index());
        u.level = 1;
        u.xp = 15;
    });
    card(&mut w, ROME, "future_victory_culture");
    let appeal = plots
        .iter()
        .map(|&p| parks::appeal(r, w.state(), p))
        .sum::<i32>();
    settle_tourism(&mut w, CHINA);
    let china = w.state().players().get(CHINA).unwrap();
    assert!(
        china
            .tourism
            .locations
            .iter()
            .any(|l| l.plot == plots[3] && l.lifetime == appeal)
    );
    assert!(
        china
            .tourism
            .locations
            .iter()
            .any(|l| l.plot == wonder && l.lifetime == 2)
    );
    let history = china.tourism.locations.clone();
    seed(&mut w, 206, 10); // level two, five stars
    let mut sim = ready(s);
    replay(&mut sim, name(unit));
    let q = prepare(r, sim.state(), ROME, unit).unwrap();
    assert_eq!((q.base_tourism, q.effective_level), (1000, 2));
    replay(&mut sim, play(unit));
    assert_eq!(
        sim.state().players().get(ROME).unwrap().cumulative_tourism[1],
        1000
    );
    assert!(evaluate_culture_victory(sim.state()).is_none());
    let mut s = sim.snapshot();
    s.world_mut(&mut context)
        .edit_unit(unit, |u| u.movement = u.movement_start);
    let mut sim = ready(s);
    assert!(sim.validate(ROME, &play(unit)).is_err());
    replay(&mut sim, promote(unit, promotion("album_cover_art")));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.move_unit(unit, wonder);
    w.edit_unit(unit, |u| u.movement = u.movement_start);
    seed(&mut w, 212, 0);
    let mut sim = ready(s);
    let q = prepare(r, sim.state(), ROME, unit).unwrap();
    assert_eq!((q.base_tourism, q.sales, q.effective_level), (1000, 150, 3));
    replay(&mut sim, play(unit));
    let s = sim.state();
    assert_eq!(s.players().get(ROME).unwrap().cumulative_tourism[1], 5500);
    assert_eq!(visiting_tourists(s, ROME), 10);
    assert_eq!(domestic_tourists(s, CHINA), 0);
    assert_eq!(s.players().get(CHINA).unwrap().tourism.locations, history);
    assert!(s.players().get(ROME).unwrap().tourism.locations.is_empty());
    assert!(s.victory().is_none());
    assert_eq!(evaluate_culture_victory(s).unwrap().winner, ROME);
    for _ in 0..s.players().slot_count() {
        let actor = sim.state().active_player();
        sim.finish_activation(actor);
        if sim.state().victory().is_some() {
            break;
        }
    }
    let victory = sim.state().victory().unwrap();
    assert_eq!((victory.kind, victory.winner), (VictoryKind::Culture, ROME));
}

#[test]
fn space_rock_university_sale_and_conversion_resolve_even_on_retirement() {
    let r = stock_rules();
    let mut s = duel();
    let home = capital(&s, ROME);
    let host = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let plot = PlotId::new(495);
    let unit = concert_at(&mut s, plot);
    let mut w = s.world_mut(&mut context);
    let faith = w.insert_religion(crate::state::Religion {
        id: c6_core::ReligionId::NONE,
        founder: ROME,
        holy_city: home,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    });
    economy::complete_item(
        &mut w,
        host,
        ProductionItem::District {
            kind: DistrictKind::Campus,
            plot,
        },
    );
    w.player_mut(ROME).unwrap().competition_rewards.band_sales = 125;
    w.edit_unit(unit, |u| {
        u.level = 2;
        u.xp = 45;
        u.promotions.insert(promotion("space_rock").index());
        u.promotions.insert(promotion("religious_rock").index());
    });
    seed(&mut w, 206, 205);
    let mut sim = ready(s);
    replay(&mut sim, name(unit));
    let q = prepare(r, sim.state(), ROME, unit).unwrap();
    assert_eq!((q.base_tourism, q.effective_level, q.sales), (500, 2, 125));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    economy::create_building(&mut w, host, BuildingKind::University);
    let mut sim = ready(s);
    let q = prepare(r, sim.state(), ROME, unit).unwrap();
    assert_eq!(q.tourism_by_result()[5], 2000);
    replay(&mut sim, play(unit));
    let s = sim.state();
    assert!(s.units().get(unit).is_none());
    assert_eq!(s.players().get(ROME).unwrap().cumulative_tourism[1], 2000);
    assert_eq!(
        s.cities().get(host).unwrap().majority_religion(),
        Some(faith)
    );
}

#[test]
fn extra_bank_slots_are_not_in_the_native_relic_building_collection() {
    use crate::progression::works::{city_slots, relic_slot};
    use crate::state::works::Venue;
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    tourism::writer(&mut w, city);
    let bank = r.buildings.iter().find(|b| b.key == "bank").unwrap().kind;
    w.add_city_building(city, bank);
    w.edit_city(city, |c| c.medici_bank = Some(bank));
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(
        city_slots(r, w.state(), c)
            .filter(|s| s.venue == Venue::Building(bank))
            .count(),
        2
    );
    assert!(relic_slot(r, w.state(), CHINA, c.plot).is_none());
}

#[test]
fn concert_checks_actual_building_sites_for_eligibility_and_value() {
    let r = stock_rules();
    let mut s = duel();
    let host = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let plot = tourism::theater(&mut s.world_mut(&mut context), host);
    let unit = concert_at(&mut s, plot);
    let mut w = s.world_mut(&mut context);
    w.set_open_borders(CHINA, ROME, true);
    let mut sim = ready(s);
    replay(&mut sim, name(unit));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let value = |s: &GameState| prepare(r, s, ROME, unit).map(|v| v.base_tourism);
    assert_eq!(value(w.state()), Some(250));
    let broadcast = r
        .buildings
        .iter()
        .find(|b| b.key == "broadcast_center")
        .unwrap()
        .kind;
    economy::create_building(&mut w, host, broadcast);
    w.pillage_building(host, broadcast);
    assert_eq!(value(w.state()), Some(1000));
    w.edit_city(host, |c| {
        c.building_plots
            .retain(|&(k, _)| k != BuildingKind::Amphitheater)
    });
    assert_eq!(value(w.state()), None);
    w.add_city_building(host, broadcast);
    assert_eq!(value(w.state()), Some(750));
}

#[test]
fn concert_caps_are_independent_of_locked_promotion_experience() {
    let r = stock_rules();
    let mut s = duel();
    let host = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let plot = tourism::theater(&mut s.world_mut(&mut context), host);
    let unit = concert_at(&mut s, plot);
    let mut sim = ready(s);
    replay(&mut sim, name(unit));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.player_mut(ROME).unwrap().tourism.bands[0].level = 4;
    w.edit_unit(unit, |u| {
        u.level = 2;
        u.xp = 90;
    });
    let q = prepare(r, w.state(), ROME, unit).unwrap();
    seed(&mut w, q.weights.iter().sum(), 0);
    let mut sim = ready(s);
    replay(&mut sim, play(unit));
    let b = &sim.state().players().get(ROME).unwrap().tourism.bands[0];
    assert_eq!(
        (b.level, b.sales, b.max_level, b.max_promotions),
        (4, 200, true, false)
    );
    assert_eq!(sim.state().units().get(unit).unwrap().xp, 90);
    let _ = tourism::checkpoint(sim.state());
}
