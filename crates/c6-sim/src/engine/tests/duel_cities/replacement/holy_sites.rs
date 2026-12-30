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
    w.edit_governors(actor, |g, posts| {
        posts[Moksha as usize] = city;
        g.earned[Moksha as usize] = 1
            | GrandInquisitor.bit()
            | CitadelOfGod.bit()
            | LayingOnOfHands.bit()
            | PatronSaint.bit();
        g.sites.push((Moksha, city, turns));
    });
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
    w.edit_player_facts(CHINA, |facts| {
        facts.pantheon = Some(BeliefId::ReligiousSettlements)
    });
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
    w.edit_player(ROME, |player| player.set_faith(200000));
    w.begin_war(ROME, CHINA, WarCause::Formal);
    (s, city, ring, roman, qin)
}

#[test]
fn copied_pressure_and_patron_saint_stack_through_recapture_but_citadel_is_a_switch() {
    let r = stock_rules();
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
            religion::city_pressure_q8(r, s, city, home),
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
        let quote = economy::religious_purchase(r, purchase.state(), ROME, city, UnitKind::Apostle)
            .unwrap();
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
            religion::city_pressure_q8(r, &recalled, city, home),
            Some((qin, base * 256))
        );

        let returned = grants::assault(branch, city, ring[4], CHINA);
        let s = returned.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.owner, CHINA);
        assert_eq!(benefits::protected_religion(s, c), Some(qin));
        assert_eq!(
            religion::city_pressure_q8(r, s, city, home),
            Some((qin, (base + 4) * 256))
        );
        assert_eq!(
            economy::religious_purchase(r, s, CHINA, city, UnitKind::Apostle)
                .unwrap()
                .promotions,
            quote.promotions
        );
        assert_eq!(culture::city_tourism_per_turn(r, s, city), Some(8));
    }
}

#[test]
fn captured_citadel_blocks_passive_and_combat_pressure_but_allows_direct_conversion() {
    let r = stock_rules();
    let (s, city, ring, roman, qin) = campaign(5);
    let mut sim = grants::assault(s, city, ring[2], ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let mut s = sim.snapshot();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_city(home, |c| c.found_religion(qin));
    assert_eq!(religion::city_pressure_q8(r, w.state(), home, city), None);
    let center = w.state().cities().get(city).unwrap().plot;
    w.edit_city(city, |c| {
        c.faiths.clear();
        c.add_religion_pressure(roman, 100);
        c.initiate_majority();
    });
    benefits::nearby_pressure(&mut w, center, Some(qin), Some((roman, CHINA)), 250);
    let c = w.state().cities().get(city).unwrap();
    assert_eq!((c.pressure_q8(roman), c.pressure_q8(qin)), (100 * 256, 0));
    let missionary = spawn_unit(&mut w, CHINA, UnitKind::Missionary, ring[3], None);
    w.edit_unit(missionary, |u| u.religion = Some(qin));
    w.set_active_player(CHINA);
    let mut sim = ready(s);
    let quote = religion::forecast_spread(r, sim.state(), CHINA, missionary).unwrap();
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
    w.edit_unit(apostle, |u| u.religion = Some(qin));
    let mut sim = ready(s);
    assert_eq!(
        religion::forecast_spread(r, sim.state(), CHINA, apostle)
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
    let price = benefits::building_cost(r, sim.state(), ROME, city, building).unwrap();
    replay(
        &mut sim,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    );
    for invested in [false, true] {
        let mut s = sim.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.edit_city(city, |c| {
            c.remove_pressure_q8(qin, i32::MAX);
            if invested {
                c.queue[0].fraction = 25;
            }
        });
        let mut sim = ready(s);
        let s = sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.majority_religion(), None);
        assert_eq!(
            economy::forecast_building(r, s, c, building),
            invested.then_some(item)
        );
        assert_eq!(
            benefits::building_cost(r, s, ROME, city, building).ok(),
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
        w.edit_unit(defender, |u| {
            u.religion = Some(qin);
            u.eligible_to_heal = true;
            u.hp = 1;
        });
        let approach = ring
            .iter()
            .copied()
            .find(|&plot| w.state().board().geometry().distance(plot, ring[0]) == 1)
            .unwrap();
        let attacker = spawn_unit(&mut w, CHINA, UnitKind::Apostle, approach, None);
        w.edit_unit(attacker, |u| {
            u.religion = Some(roman);
            u.attacks_remaining = 1;
        });
        w.set_active_player(CHINA);
        let mut sim = ready(s);
        let s = sim.state();
        let district = s
            .districts()
            .get(s.board().district(ring[0]).unwrap())
            .unwrap();
        let city = s.cities().get(city).unwrap();
        let faith = crate::engine::healing::holy_site_faith(r, s, district, city);
        assert!(faith >= 6);
        let recovered = crate::engine::healing::recovery(
            crate::World::from_parts(r, s, sim.runtime()),
            s.units().get(defender).unwrap(),
        );
        assert_eq!(recovered, if turns == 5 { 99 } else { (3 * faith) as i16 });
        let mode = AttackMode::Theological;
        let plot = ring[0];
        let plan = combat::prepare_unit_attack(
            crate::World::from_parts(r, s, sim.runtime()),
            CHINA,
            attacker,
            mode,
            plot,
        )
        .unwrap();
        let f = combat::forecast_attack(crate::World::from_parts(r, s, sim.runtime()), plan);
        assert_eq!(
            f.defender_strength,
            i32::from(r.unit(UnitKind::Missionary).religious_strength)
                + 15
                - 10 // 99 damage rounds to a ten-point penalty.
                + faith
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
    let r = stock_rules();
    let (mut s, city, ring, _, qin) = campaign(5);
    let home = capital(&s, CHINA);
    let plot = s.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    benefits::change(&mut w, city, |c| c.remove_pressure_q8(qin, i32::MAX));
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
    w.edit_city(next, |c| c.found_religion(qin));
    assert_eq!(
        religion::city_pressure_q8(r, w.state(), next, home),
        Some((qin, 4 * 256))
    );
}

#[test]
fn defeat_of_the_founder_keeps_the_faith_without_an_opposing_victory_claim() {
    let r = stock_rules();
    let (s, city, ring, _, qin) = campaign(5);
    let mut sim = grants::assault(s, city, ring[2], ROME);
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let beijing = capital(w.state(), CHINA);
    w.edit_city(beijing, |c| {
        c.found_religion(qin);
        c.hp = 1;
    });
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
        economy::religious_purchase(r, s, ROME, city, UnitKind::Apostle)
            .unwrap()
            .religion,
        qin
    );
}
