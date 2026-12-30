use super::*;
use PlayerKind::{Barbarian, Major};
use c6_core::{BuildingKind, DistrictKind, UnitKind};
use c6_core::{PromotionKind, ReligionId};
use c6_rules::{CityState, GovernorKind, GovernorPromotion as Title};
use c6_sim::progression::religion::apply_found_religion;

fn promotion(key: &str) -> PromotionKind {
    stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind
}
fn promote(unit: UnitId, key: &str) -> Command {
    Command::Unit(UnitOrder::PromoteUnit {
        unit,
        promotion: promotion(key),
    })
}
fn moksha(w: &mut WorldMut<'_>, city: CityId, turns: u8) {
    let g = GovernorKind::Moksha;
    w.edit_governors(A, |gov, posts| {
        posts[g as usize] = city;
        gov.earned[g as usize] =
            1 | Title::LayingOnOfHands.bit() | Title::CitadelOfGod.bit() | Title::PatronSaint.bit();
        gov.sites.push((g, city, turns));
    });
}
fn produce(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    economy::complete_item(w, city, item);
}

#[test]
fn yerevan_mont_st_michel_and_patron_saint_keep_grants_and_choices_separate() {
    let r = stock_rules();
    let (mut sim, (old, new, other)) = scenario(&[Major, Major, PlayerKind::CityState], |w| {
        let home = found(w, A, 2);
        let rival = found(w, B, 12);
        found(w, C, 19);
        w.player_mut(C).unwrap().city_state = Some(CityState::Yerevan);
        w.set_met(A, C);
        w.add_envoys(A, C, 3);
        moksha(w, home, 5);
        for (owner, x, city, founder, follower) in [
            (A, 2, home, "tithe", "work_ethic"),
            (B, 12, rival, "religious_unity", "feed_the_world"),
        ] {
            let prophet = spawn(w, owner, UnitKind::GreatProphet, x);
            apply_found_religion(w, owner, prophet, city, belief(founder), belief(follower));
        }
        let old = spawn(w, A, UnitKind::Apostle, 6);
        let kind = r
            .wonders
            .iter()
            .find(|d| d.key == "mont_st_michel")
            .unwrap()
            .kind;
        produce(
            w,
            home,
            ProductionItem::Wonder {
                kind,
                plot: plot(3),
            },
        );
        produce(w, home, ProductionItem::Unit(UnitKind::Apostle));
        produce(w, rival, ProductionItem::Unit(UnitKind::Apostle));
        let new = *w.state().players().get(A).unwrap().units.last().unwrap();
        let other = *w.state().players().get(B).unwrap().units.last().unwrap();
        w.edit_unit(new, |u| u.hp = 63);
        (old, new, other)
    });
    let martyr = promotion("martyr");
    for id in [old, new] {
        let u = sim.state().units().get(id).unwrap();
        assert!(u.has_promotion(martyr));
        assert_eq!(u.level, 0);
    }
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.iter_legal_promotions(new).count(), 8);
    assert!(
        !view
            .iter_legal_promotions(new)
            .collect::<Vec<_>>()
            .contains(&martyr)
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .iter_legal_promotions(other)
            .collect::<Vec<_>>()
            .len(),
        3
    );
    assert_eq!(sim.state().unit_grants(new).stored_promotions, 1);
    assert!(sim.execute(A, promote(new, "martyr")).is_err());
    sim.execute(A, promote(new, "orator")).unwrap();
    let u = sim.state().units().get(new).unwrap();
    assert_eq!((u.level, u.hp, u.charges), (1, 63, 5));
    assert!(u.can_promote());
    assert_eq!(sim.state().unit_grants(new).stored_promotions, 0);
    assert!(sim.validate(A, &promote(new, "debater")).is_err());
    let mut sim = crate::pacts::reload(&sim, A, 2);
    end(&mut sim, A);
    end(&mut sim, B);
    sim.execute(C, Command::EndTurn).unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.iter_legal_promotions(new).count(), 7);
    sim.execute(A, promote(new, "debater")).unwrap();
    let u = sim.state().units().get(new).unwrap();
    assert_eq!(u.level, 2);
    assert!(!u.can_promote());
}

#[test]
fn pilgrim_waits_for_movement_then_consumes_its_grant_exactly_once() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let k = r
            .natural_wonders
            .iter()
            .position(|s| s.name == "Ik-Kil")
            .unwrap();
        w.set_natural_wonder(plot(8), c6_core::NaturalWonderKind::new(k as u16));
        let id = spawn(w, A, UnitKind::Apostle, 7);
        w.edit_unit(id, |u| u.xp = u.xp_for_next_level());
        id
    });
    sim.execute(A, promote(unit, "pilgrim")).unwrap();
    let mut sim = crate::pacts::reload(&sim, A, 2);
    end(&mut sim, A);
    end(&mut sim, B);
    assert_eq!(sim.state().unit_grants(unit).deferred_charges, 3);
    for (x, expected) in [(6, 3), (7, 6), (6, 6), (7, 6)] {
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) }),
        )
        .unwrap();
        assert_eq!(sim.state().units().get(unit).unwrap().charges, expected);
    }
    assert_eq!(sim.state().unit_grants(unit).deferred_charges, 0);
}

#[test]
fn heathen_conversion_includes_own_plot_excludes_other_layers_and_spends_one_charge() {
    for charges in [1, 3] {
        let (mut sim, (unit, first, second, other, far)) =
            scenario(&[Major, Major, Barbarian], |w| {
                found(w, A, 2);
                found(w, B, 18);
                let unit = spawn(w, A, UnitKind::Apostle, 7);
                w.edit_unit(unit, |u| {
                    u.charges = charges;
                    u.promotions.insert(promotion("heathen_conversion").index());
                });
                let first = spawn(w, C, UnitKind::Warrior, 7);
                w.edit_unit(first, |u| {
                    u.hp = 42;
                    u.xp = 7;
                });
                (
                    unit,
                    first,
                    spawn(w, C, UnitKind::Warrior, 6),
                    spawn(w, C, UnitKind::Missionary, 8),
                    spawn(w, C, UnitKind::Warrior, 9),
                )
            });
        let action = Command::Religion(ReligionOrder::ConvertBarbarians { unit });
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_convert_barbarians(unit)
        );
        assert!(
            !PlayerView::from_simulator(&sim, B)
                .unwrap()
                .can_convert_barbarians(unit)
        );
        sim.execute(A, action.clone()).unwrap();
        let alive = sim.state().units();
        assert_eq!(
            alive.get(unit).map(|u| u.charges),
            if charges == 1 { None } else { Some(2) }
        );
        assert!(alive.get(first).is_none() && alive.get(second).is_none());
        let [second, first]: [UnitId; 2] = sim
            .state()
            .players()
            .get(A)
            .unwrap()
            .units
            .iter()
            .copied()
            .filter(|&id| id != unit)
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        assert_eq!(alive.get(second).unwrap().plot, plot(6));
        assert_eq!(alive.get(first).unwrap().plot, plot(7));
        for id in [first, second] {
            let u = alive.get(id).unwrap();
            assert!(u.acted_this_turn);
            assert_eq!(sim.state().captured_from(id), Some(C));
            assert_eq!(u.owner, A);
            assert!(u.movement.is_zero());
        }
        let u = alive.get(first).unwrap();
        assert_eq!((u.hp, u.xp), (42, 7));
        for id in [other, far] {
            assert_eq!(alive.get(id).unwrap().owner, C);
        }
        assert!(sim.validate(A, &action).is_err());
    }
}

#[test]
fn proselytizer_evicts_three_quarters_and_vendor_pays_only_first_conversion() {
    let (mut sim, (city, rel, old, first, second)) = scenario(&[Major; 2], |w| {
        let home = found(w, A, 2);
        let city = found(w, B, 12);
        found(w, B, 18);
        let prophet = spawn(w, A, UnitKind::GreatProphet, 2);
        let rel = apply_found_religion(w, A, prophet, home, belief("tithe"), belief("work_ethic"));
        let prophet = spawn(w, B, UnitKind::GreatProphet, 12);
        let old = apply_found_religion(
            w,
            B,
            prophet,
            city,
            belief("religious_unity"),
            belief("feed_the_world"),
        );
        let first = spawn(w, A, UnitKind::Apostle, 11);
        let second = spawn(w, A, UnitKind::Apostle, 13);
        for unit in [first, second] {
            w.edit_unit(unit, |u| {
                u.religion = Some(rel);
                u.hp = 80;
                for key in ["proselytizer", "translator", "indulgence_vendor"] {
                    u.promotions.insert(promotion(key).index());
                }
            });
        }
        (city, rel, old, first, second)
    });
    let gold = sim.state().players().get(A).unwrap().gold;
    let pressure =
        |sim: &Simulator, id: ReligionId| sim.state().cities().get(city).unwrap().pressure_q8(id);
    let before = pressure(&sim, old);
    assert!(before > 0);
    for (n, unit) in [(1, first), (2, second)] {
        sim.execute(A, Command::Religion(ReligionOrder::SpreadReligion { unit }))
            .unwrap();
        assert_eq!(pressure(&sim, old), before / 4i32.pow(n));
        assert_eq!(pressure(&sim, rel), 600 * 256 * n as i32);
        assert_eq!(sim.state().players().get(A).unwrap().gold, gold + 10000);
    }
}

#[test]
fn chaplain_and_medic_stack_for_regular_units_but_apostles_use_holy_site_faith() {
    let r = stock_rules();
    for turns in [4, 5] {
        let (mut sim, (warrior, chaplain, patient, far)) = scenario(&[Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            moksha(w, city, turns);
            produce(
                w,
                city,
                ProductionItem::District {
                    kind: DistrictKind::HolySite,
                    plot: plot(3),
                },
            );
            w.add_city_building(city, BuildingKind::Shrine);
            w.add_city_building(city, BuildingKind::Temple);
            let warrior = spawn(w, A, UnitKind::Warrior, 2);
            let chaplain = spawn(w, A, UnitKind::Apostle, 2);
            let patient = spawn(w, A, UnitKind::Missionary, 3);
            let far = spawn(w, A, UnitKind::Apostle, 8);
            let medic = r.units.iter().find(|u| u.key == "medic").unwrap().kind;
            spawn(w, A, medic, 3);
            w.edit_unit(chaplain, |u| {
                u.promotions.insert(promotion("chaplain").index());
            });
            for unit in [warrior, chaplain, patient, far] {
                w.edit_unit(unit, |u| u.hp = 12);
            }
            (warrior, chaplain, patient, far)
        });
        let faith = (r.building(BuildingKind::Shrine).yields.faith
            + r.building(BuildingKind::Temple).yields.faith
            + economy::district_adjacency_yields(r, sim.state(), DistrictKind::HolySite, plot(3))
                .faith)
            / 100;
        end(&mut sim, A);
        for unit in [warrior, chaplain, patient, far] {
            assert_eq!(sim.state().units().get(unit).unwrap().hp, 12);
        }
        end(&mut sim, B);
        let hp = |unit| sim.state().units().get(unit).unwrap().hp;
        assert_eq!(hp(warrior), if turns == 5 { 100 } else { 72 });
        for id in [chaplain, patient] {
            assert_eq!(
                hp(id),
                if turns == 5 {
                    100
                } else {
                    12 + 3 * faith as i16
                }
            );
        }
        assert_eq!(hp(far), 12);
    }
}

fn end(sim: &mut Simulator, actor: PlayerId) {
    for obligation in sim.obligations(actor) {
        let view = PlayerView::from_simulator(sim, actor).unwrap();
        let cmd = match obligation {
            Obligation::ChooseTech => Command::Progression(ProgressionOrder::ChooseTech {
                tech: view.iter_available_techs().collect::<Vec<_>>()[0],
            }),
            Obligation::ChooseCivic => Command::Progression(ProgressionOrder::ChooseCivic {
                civic: view.iter_available_civics().collect::<Vec<_>>()[0],
            }),
            Obligation::ChooseProduction(city) => Command::City(CityOrder::Produce {
                append: false,
                city,
                item: ProductionItem::Unit(UnitKind::Warrior),
            }),
            _ => panic!("unexpected obligation {obligation:?}"),
        };
        sim.execute(actor, cmd).unwrap();
    }
    sim.execute(actor, Command::EndTurn).unwrap();
}

#[test]
fn holy_waters_heals_foreign_faith_but_grand_inquisitor_favors_the_local_majority() {
    let (mut sim, (attacker, defender)) = scenario(&[Major; 2], |w| {
        let home = found(w, A, 2);
        let other = found(w, B, 18);
        produce(
            w,
            home,
            ProductionItem::District {
                kind: DistrictKind::HolySite,
                plot: plot(3),
            },
        );
        w.add_city_building(home, BuildingKind::Shrine);
        let prophet = spawn(w, A, UnitKind::GreatProphet, 2);
        let majority =
            apply_found_religion(w, A, prophet, home, belief("tithe"), belief("work_ethic"));
        w.edit_religion(majority, |r| r.enhancer = Some(belief("holy_waters")));
        let prophet = spawn(w, B, UnitKind::GreatProphet, 18);
        let minority = apply_found_religion(
            w,
            B,
            prophet,
            other,
            belief("religious_unity"),
            belief("feed_the_world"),
        );
        moksha(w, home, 5);
        w.edit_governors(A, |gov, _| {
            gov.earned[GovernorKind::Moksha as usize] |= Title::GrandInquisitor.bit()
        });
        let attacker = spawn(w, A, UnitKind::Apostle, 4);
        let defender = spawn(w, B, UnitKind::Missionary, 3);
        w.edit_unit(attacker, |u| u.religion = Some(majority));
        w.edit_unit(defender, |u| {
            u.religion = Some(minority);
            u.hp = 50;
        });
        (attacker, defender)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let attacks = view.iter_legal_attacks(attacker).collect::<Vec<_>>();
    assert_eq!(attacks[0].forecast.attacker_strength, 120);
    end(&mut sim, A);
    end(&mut sim, B);
    assert_eq!(sim.state().units().get(defender).unwrap().hp, 60);
}
