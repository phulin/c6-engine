//! The religion component is copied before the city loses its governor.
//! Replay each command from the live campaign and a serialized checkpoint.
use super::*;
use crate::progression::religion::{self, benefits};
use crate::state::{Religion, VictoryKind, diplomacy::WarCause};
use c6_core::ReligionId;
use c6_core::{BeliefId, BuildingKind, UnitKind};
use c6_rules::{GovernorKind::Moksha, GovernorPromotion::*};

fn post(w: &mut WorldMut<'_>, city: CityId, turns: u8) {
    let actor = w.state().cities().get(city).unwrap().owner;
    w.set_governor_assignment(actor, Moksha, city);
    w.set_governor_earned(
        actor,
        Moksha,
        1 | GrandInquisitor.bit() | CitadelOfGod.bit() | LayingOnOfHands.bit() | PatronSaint.bit(),
    );
    w.add_governor_site(actor, Moksha, city, turns);
}

fn campaign(turns: u8) -> (GameState, CityId, Vec<PlotId>, ReligionId, ReligionId) {
    let r = stock_rules();
    let (mut s, city, ring) = grants::settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::HolySite,
            plot: ring[0],
        },
    );
    for kind in [BuildingKind::Shrine, BuildingKind::Temple] {
        economy::create_building(&mut w, city, kind);
    }
    let roman = w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder: ROME,
        holy_city: capital(w.state(), ROME),
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::ChoralMusic,
        enhancer: None,
        worship: None,
    });
    let worship = r
        .beliefs
        .iter()
        .find(|b| b.worship_building.is_some())
        .unwrap()
        .id;
    w.set_pantheon(CHINA, Some(BeliefId::ReligiousSettlements));
    let prophet = spawn_unit(&mut w, CHINA, UnitKind::GreatProphet, ring[0], None);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::FoundReligionAs {
            kind: c6_rules::ReligionKind::Taoism,
            custom_name: None,
            prophet,
            founder_belief: worship,
            follower_belief: BeliefId::WorkEthic,
        }),
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let qin = w.state().players().get(CHINA).unwrap().religion.unwrap();
    assert_eq!(
        w.state().religion_identity(qin).unwrap().kind(),
        c6_rules::ReligionKind::Taoism
    );
    post(&mut w, city, turns);
    w.set_faith(ROME, 200000);
    w.begin_war(ROME, CHINA, WarCause::Formal);
    (s, city, ring, roman, qin)
}

#[test]
fn copied_pressure_and_patron_saint_stack_through_recapture_but_citadel_is_a_switch() {
    for turns in [4, 5] {
        let (s, city, ring, roman, qin) = campaign(turns);
        let home = capital(&s, CHINA);
        let before = s.cities().get(city).unwrap().faiths.clone();
        let mut sim = grants::assault(s, city, ring[2], ROME);
        replay(&mut sim, decide(city, CaptureDisposition::Keep));
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.faiths, before);
        assert_eq!(s.players().get(CHINA).unwrap().governor_at(city), None);
        let active = turns == 5;
        let base = if active { 8 } else { 4 };
        assert_eq!(
            religion::city_pressure_q8(s, city, home),
            Some((qin, base * 256))
        );
        assert_eq!(benefits::protected_religion(s, c), active.then_some(roman));
        let mut branch = s.clone();
        let mut context = crate::SimRuntime::setup();
        let mut w = branch.world_mut(&mut context);
        let old = w.state().cities().get(home).unwrap().pressure_q8(qin);
        religion::settle_pressure(&mut w, CHINA);
        assert_eq!(
            w.state().cities().get(home).unwrap().pressure_q8(qin),
            old + base * 256
        );
        post(&mut w, city, 5);
        let mut purchase = ready(branch.clone());
        let quote =
            economy::religious_purchase(purchase.state(), ROME, city, UnitKind::Apostle).unwrap();
        assert_eq!(
            (quote.religion, quote.promotions),
            (qin, 2 + u8::from(active))
        );
        replay(
            &mut purchase,
            Command::City(CityOrder::Purchase {
                currency: crate::economy::Currency::Faith,
                city,
                item: crate::state::ProductionItem::Unit(UnitKind::Apostle),
            }),
        );
        let (id, unit) = purchase
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::Apostle)
            .unwrap();
        assert_eq!((unit.religion, unit.plot), (Some(qin), quote.plot));
        assert_eq!(
            purchase.state().unit_grants(id).stored_promotions,
            quote.promotions - 1
        );

        let mut recalled = branch.clone();
        recalled
            .world_mut(&mut context)
            .unassign_governor(ROME, city);
        assert_eq!(
            benefits::protected_religion(&recalled, recalled.cities().get(city).unwrap()),
            None
        );
        assert_eq!(
            religion::city_pressure_q8(&recalled, city, home),
            Some((qin, base * 256))
        );

        let returned = grants::assault(branch, city, ring[4], CHINA);
        let s = returned.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.owner, CHINA);
        assert_eq!(benefits::protected_religion(s, c), Some(qin));
        assert_eq!(
            religion::city_pressure_q8(s, city, home),
            Some((qin, (base + 4) * 256))
        );
        assert_eq!(
            economy::religious_purchase(s, CHINA, city, UnitKind::Apostle)
                .unwrap()
                .promotions,
            quote.promotions
        );
        assert_eq!(culture::city_tourism_per_turn(s, city), Some(8));
    }
}

#[test]
fn captured_citadel_blocks_passive_and_combat_pressure_but_allows_direct_conversion() {
    let (s, city, ring, roman, qin) = campaign(5);
    let mut sim = grants::assault(s, city, ring[2], ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let mut s = sim.snapshot();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.found_city_religion(home, qin);
    assert_eq!(religion::city_pressure_q8(w.state(), home, city), None);
    let center = w.state().cities().get(city).unwrap().plot;
    w.set_city_faiths(city, Vec::new());
    w.add_city_religion_pressure(city, roman, 100);
    w.set_city_initiated(city, roman);
    benefits::nearby_pressure(&mut w, center, Some(qin), Some((roman, CHINA)), 250);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!((c.pressure_q8(roman), c.pressure_q8(qin)), (100 * 256, 0));
    let missionary = spawn_unit(&mut w, CHINA, UnitKind::Missionary, ring[3], None);
    w.set_unit_religion(missionary, Some(qin));
    w.set_active_player(CHINA);
    let mut sim = ready(s);
    let quote = religion::forecast_spread(sim.state(), CHINA, missionary).unwrap();
    assert_eq!(quote.majority, Some(qin));
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::SpreadReligion { unit: missionary }),
    );
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(
        (c.followers(qin), c.pressure_q8(qin)),
        (quote.followers, quote.added_q8)
    );
    assert_eq!(c.majority_religion(), quote.majority);
    // One of Rome's two cities is insufficient. Convert its capital too.
    assert!(sim.state().victory().is_none());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let rome = capital(w.state(), ROME);
    let plot = w.state().cities().get(rome).unwrap().plot;
    let from = w
        .state()
        .board()
        .geometry()
        .neighborhood(plot, 1)
        .skip(1)
        .find(|&p| w.state().board().is_passable_land(p))
        .unwrap();
    let apostle = spawn_unit(&mut w, CHINA, UnitKind::Apostle, from, None);
    w.set_unit_religion(apostle, Some(qin));
    let mut sim = ready(s);
    assert_eq!(
        religion::forecast_spread(sim.state(), CHINA, apostle)
            .unwrap()
            .majority,
        Some(qin)
    );
    replay(
        &mut sim,
        Command::Religion(ReligionOrder::SpreadReligion { unit: apostle }),
    );
    let victory = sim.state().victory().unwrap();
    assert_eq!(
        (victory.winner, victory.kind),
        (CHINA, VictoryKind::Religion)
    );
}

#[test]
fn invested_worship_site_can_be_purchased_after_losing_its_majority() {
    let r = stock_rules();
    let (s, city, ring, _, qin) = campaign(4);
    let mut sim = grants::assault(s, city, ring[2], ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let building = r
        .belief(sim.state().religions().get(qin).unwrap().worship.unwrap())
        .worship_building
        .unwrap();
    let item = ProductionItem::Building(building);
    let price = benefits::building_cost(sim.state(), ROME, city, building).unwrap();
    replay(
        &mut sim,
        Command::City(CityOrder::Produce {
            placement: crate::state::QueuePlacement::Replace(0),
            city,
            item,
        }),
    );
    for invested in [false, true] {
        let mut s = sim.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.remove_city_pressure_q8(city, qin, i32::MAX);
        if invested {
            w.set_city_order_fraction(city, 0, 25);
        };
        let mut sim = ready(s);
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.majority_religion(), None);
        assert_eq!(
            economy::forecast_building(s, c, building),
            invested.then_some(item)
        );
        assert_eq!(
            benefits::building_cost(s, ROME, city, building).ok(),
            invested.then_some(price)
        );
        let cmd = Command::City(CityOrder::Purchase {
            currency: crate::economy::Currency::Faith,
            city,
            item: crate::state::ProductionItem::Building(building),
        });
        assert_eq!(sim.validate(ROME, &cmd).is_ok(), invested);
        if invested {
            let before = s.players().get(ROME).unwrap().faith;
            replay(&mut sim, cmd);
            assert_eq!(
                sim.state().players().get(ROME).unwrap().faith,
                before - price
            );
            assert!(
                sim.state()
                    .cities()
                    .get(city)
                    .unwrap()
                    .has_operating_building(building)
            );
        }
    }
}

#[test]
fn theological_strength_uses_the_local_majority_and_recovery_uses_the_new_owner() {
    let r = stock_rules();
    for turns in [4, 5] {
        let (s, city, ring, roman, qin) = campaign(turns);
        let mut sim = grants::assault(s, city, ring[2], ROME);
        replay(&mut sim, decide(city, CaptureDisposition::Keep));
        let mut s = sim.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let defender = spawn_unit(&mut w, ROME, UnitKind::Missionary, ring[0], None);
        w.set_unit_religion(defender, Some(qin));
        w.set_unit_eligible_to_heal(defender, true);
        w.set_unit_hp(defender, 1);
        let approach = ring
            .iter()
            .copied()
            .find(|&plot| w.state().board().geometry().distance(plot, ring[0]) == 1)
            .unwrap();
        let attacker = spawn_unit(&mut w, CHINA, UnitKind::Apostle, approach, None);
        w.set_unit_religion(attacker, Some(roman));
        w.set_unit_attacks_remaining(attacker, 1);
        w.set_active_player(CHINA);
        let mut sim = ready(s);
        let s = sim.state();
        let district = s
            .districts()
            .get(s.board().district(ring[0]).unwrap())
            .unwrap();
        let city = s.cities().get(city).unwrap();
        let faith = crate::engine::healing::holy_site_faith(s, district, city);
        assert!(faith >= 6);
        let recovered = crate::engine::healing::recovery(s, s.units().get(defender).unwrap());
        assert_eq!(recovered, if turns == 5 { 99 } else { (3 * faith) as i16 });
        let mode = AttackMode::Theological;
        let plot = ring[0];
        let plan = combat::prepare_unit_attack(s, CHINA, attacker, mode, plot).unwrap();
        let f = combat::forecast_attack(s, plan);
        assert_eq!(
            f.defender_strength,
            i32::from(r.unit(UnitKind::Missionary).religious_strength)
                + 15
                - 10 // 99 damage rounds to a ten-point penalty.
                // XP2 uses the last AllowsHolyCity row (Lavra) for strength.
                + if turns == 5 { 10 } else { 0 }
        );
        replay(
            &mut sim,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode,
                plot,
            }),
        );
        assert!(sim.state().units().get(defender).is_none());
    }
}

#[test]
fn razing_resets_copied_modifiers_and_previous_majority_but_preserves_the_holy_plot() {
    let (mut s, city, ring, _, qin) = campaign(5);
    let home = capital(&s, CHINA);
    let plot = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    benefits::remove_pressure(&mut w, city, None, qin, i32::MAX);
    assert!(
        w.state()
            .congress()
            .last_holy_majorities
            .contains(&(plot, qin))
    );
    let mut sim = grants::assault(s, city, ring[2], ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Raze));
    assert!(
        sim.state()
            .religions()
            .get(qin)
            .unwrap()
            .holy_city
            .is_none()
    );
    assert!(sim.state().congress().last_holy_majorities.is_empty());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let settler = spawn_unit(&mut w, ROME, UnitKind::Settler, plot, None);
    let mut sim = ready(s);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: String::new(),
        }),
    );
    let mut s = sim.snapshot();
    let (next, c) = s.city_at_plot(plot).unwrap();
    assert_ne!(next, city);
    assert_eq!(s.religions().get(qin).unwrap().holy_city, next);
    assert_eq!(c.inherited_religion, Default::default());
    assert!(c.majority_religion().is_none());
    let mut w = s.world_mut(&mut context);
    w.found_city_religion(next, qin);
    assert_eq!(
        religion::city_pressure_q8(w.state(), next, home),
        Some((qin, 4 * 256))
    );
}

#[test]
fn defeat_of_the_founder_keeps_the_faith_without_an_opposing_victory_claim() {
    let (s, city, ring, _, qin) = campaign(5);
    let mut sim = grants::assault(s, city, ring[2], ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let beijing = capital(w.state(), CHINA);
    w.found_city_religion(beijing, qin);
    w.set_city_hp(beijing, 1);
    let plot = w.state().cities().get(beijing).unwrap().plot;
    let from = w
        .state()
        .board()
        .geometry()
        .neighborhood(plot, 1)
        .skip(1)
        .find(|&p| {
            w.state().board().is_passable_land(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    let warrior = spawn_unit(&mut w, ROME, UnitKind::Warrior, from, None);
    let mut sim = ready(s);
    replay(&mut sim, attack(warrior, plot));
    if sim.state().pending_capture().is_some() {
        replay(&mut sim, decide(beijing, CaptureDisposition::Keep));
    }
    let s = sim.state();
    assert!(!s.players().get(CHINA).unwrap().alive);
    assert_eq!(s.victory().unwrap().kind, VictoryKind::Domination);
    assert_eq!(
        culture::majority_religion(s, s.players().get(ROME).unwrap()),
        Some(qin)
    );
    assert_eq!(religion::evaluate_religious_victory(s), None);
    assert_eq!(s.religions().get(qin).unwrap().founder, CHINA);
    assert_eq!(s.religions().get(qin).unwrap().holy_city, city);
    assert_eq!(
        economy::religious_purchase(s, ROME, city, UnitKind::Apostle)
            .unwrap()
            .religion,
        qin
    );
}

#[test]
fn copied_pressure_does_not_reattach_choral_music_until_followers_change() {
    let (mut s, city, _, roman, qin) = campaign(4);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let shrine = |s: &GameState| {
        economy::building_output_before_happiness(s, city, BuildingKind::Shrine)
            .unwrap()
            .culture
    };
    w.add_city_religion_pressure(city, roman, 10_000);
    assert_eq!(shrine(w.state()), 200);
    crate::lifecycle::ownership::transfer(&mut w, city, ROME, 100);
    assert_eq!(
        w.cities().get(city).unwrap().majority_religion(),
        Some(roman)
    );
    assert_eq!(shrine(w.state()), 0);
    for (faith, amount) in [(qin, 30_000), (roman, 60_000)] {
        let old = benefits::Majority::of(w.cities().get(city).unwrap());
        w.add_city_religion_pressure(city, faith, amount);
        old.changed(&mut w, city);
    }
    assert_eq!(shrine(w.state()), 200);
}
