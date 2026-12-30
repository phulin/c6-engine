use super::*;
use c6_core::{BuildingKind, DistrictKind, ResourceKind, TechKind, UnitKind};
use c6_core::{GovernmentKind, Yields};
use c6_rules::{Channel, GreatPersonClass, TargetKind};
use c6_sim::state::ProductionItem;
use c6_sim::{
    diplomacy,
    modifiers::{self, EvalContext},
};

fn government(key: &str) -> GovernmentKind {
    stock_rules()
        .governments
        .iter()
        .find(|g| g.key == key)
        .unwrap()
        .kind
}
fn building(key: &str) -> c6_core::BuildingKind {
    stock_rules()
        .buildings
        .iter()
        .find(|b| b.key == key)
        .unwrap()
        .kind
}
fn regime(w: &mut WorldMut<'_>, g: GovernmentKind, legacy: bool) {
    let r = stock_rules();
    let p = w.player_mut(A).unwrap();
    p.set_government(if legacy { GovernmentKind::Chiefdom } else { g });
    p.active_policies_mut().clear();
    if legacy {
        p.government_legacies.insert(g.index());
        let policy = r
            .policies
            .iter()
            .find(|p| p.restriction == PolicyRestriction::Legacy(g))
            .unwrap();
        p.active_policies_mut().push(policy.kind);
    }
}
fn district(w: &mut WorldMut<'_>, city: CityId, kind: c6_core::DistrictKind, x: u32) {
    economy::complete_item(
        w,
        city,
        ProductionItem::District {
            kind,
            plot: plot(x),
        },
    );
}
fn flat(w: &WorldMut<'_>, city: CityId, channel: Channel) -> Yields {
    modifiers::sum_yields(
        stock_rules(),
        w.state(),
        TargetKind::City,
        channel,
        &EvalContext::for_city(A, city),
    )
}
fn amount(w: &WorldMut<'_>, city: CityId, channel: Channel) -> i32 {
    modifiers::sum_i32(
        stock_rules(),
        w.state(),
        TargetKind::City,
        channel,
        &EvalContext::for_city(A, city),
    )
}
#[test]
fn all_legacy_cards_unlock_only_outside_their_own_government() {
    use c6_sim::progression::policy_available;
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        let mut count = 0;
        for def in &r.policies {
            let PolicyRestriction::Legacy(g) = def.restriction else {
                continue;
            };
            count += 1;
            let p = w.player_mut(A).unwrap();
            let allowed = |p: &Player| policy_available(p, c6_rules::Era::Atomic, def);
            assert!(!allowed(&p));
            p.government_legacies.insert(g.index());
            assert!(allowed(&p));
            p.set_government(g);
            assert!(!allowed(&p));
            p.set_government(GovernmentKind::Chiefdom);
            assert!(!def.modifiers.is_empty());
        }
        assert_eq!(count, 9);
    });
}

#[test]
fn autocracy_counts_palace_plaza_tiers_and_operating_diplomatic_buildings() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let capital = found(w, A, 2);
        let city = found(w, A, 9);
        found(w, B, 18);
        for key in [
            "gov_wide",
            "gov_spies",
            "gov_science",
            "consulate",
            "chancery",
        ] {
            w.add_city_building(city, building(key));
        }
        w.pillage_building(city, building("consulate"));
        let base = flat(w, city, Channel::YieldFlat);
        let cap = flat(w, capital, Channel::YieldFlat);
        for legacy in [false, true] {
            regime(w, GovernmentKind::Autocracy, legacy);
            assert_eq!(
                flat(w, capital, Channel::YieldFlat),
                cap + Yields::whole(1, 1, 1, 1, 1, 1)
            );
            assert_eq!(
                flat(w, city, Channel::YieldFlat),
                base + Yields::whole(4, 4, 4, 4, 4, 4)
            );
        }
        w.remove_city_building(city, building("gov_spies"));
        w.add_city_building(city, building("queens_bibliotheque"));
        assert_eq!(
            flat(w, city, Channel::YieldFlat),
            base + Yields::whole(3, 3, 3, 3, 3, 3)
        );
    });
}

#[test]
fn monarchy_walls_and_favor_survive_but_the_envoy_multiplier_does_not() {
    let r = stock_rules();
    for legacy in [false, true] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            for b in [
                BuildingKind::AncientWalls,
                BuildingKind::MedievalWalls,
                BuildingKind::RenaissanceWalls,
            ] {
                w.add_city_building(city, b);
            }
            let before = economy::city_housing(r, w.state(), city);
            regime(w, GovernmentKind::Monarchy, legacy);
            assert_eq!(economy::city_housing(r, w.state(), city), before + 3);
            let p = w.state().players().get(A).unwrap();
            let old = (p.diplomatic_favor, p.influence_points);
            diplomacy::settle_influence(w, A);
            let p = w.state().players().get(A).unwrap();
            assert_eq!(
                (p.diplomatic_favor - old.0, p.influence_points - old.1),
                if legacy { (2, 100) } else { (4, 750) }
            );
            w.pillage_building(city, BuildingKind::RenaissanceWalls);
            assert_eq!(amount(w, city, Channel::DiplomaticFavor), 0);
            assert_eq!(economy::city_housing(r, w.state(), city), before + 2);
        });
    }
}

#[test]
fn classical_republic_city_effects_and_empire_great_person_multiplier() {
    for legacy in [false, true] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            let empty = found(w, A, 10);
            found(w, B, 18);
            district(w, city, DistrictKind::Campus, 3);
            regime(w, GovernmentKind::ClassicalRepublic, legacy);
            for channel in [Channel::Amenities, Channel::Housing] {
                assert_eq!(amount(w, city, channel), 1);
                assert_eq!(amount(w, empty, channel), 0);
            }
            c6_sim::progression::great_people::settle_great_people(w, A);
            assert_eq!(
                w.state().players().get(A).unwrap().gp_points[GreatPersonClass::Scientist as usize],
                if legacy { 100 } else { 114 }
            );
        });
    }
}

#[test]
fn governor_effects_begin_on_establishment_and_keep_only_the_inherent_bonuses() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        let empty = found(w, A, 10);
        found(w, B, 18);
        let g = c6_rules::GovernorKind::Victor;
        w.assign_governor(A, g, city);
        w.edit_city(city, |c| c.population = 7);
        let base = flat(w, city, Channel::YieldFlat);
        let pct = flat(w, city, Channel::LocalYieldPercent);
        let elsewhere = flat(w, empty, Channel::LocalYieldPercent);
        regime(w, GovernmentKind::Communism, false);
        for _ in 0..g.turns_to_establish() {
            assert_eq!(
                flat(w, city, Channel::YieldFlat).production,
                base.production
            );
            w.advance_governors(A);
        }
        for legacy in [false, true] {
            regime(w, GovernmentKind::Communism, legacy);
            assert_eq!(
                flat(w, city, Channel::YieldFlat).production,
                base.production + 420
            );
            for (id, initial) in [(city, pct), (empty, elsewhere)] {
                assert_eq!(
                    flat(w, id, Channel::LocalYieldPercent).science,
                    initial.science + if legacy { 0 } else { 10 }
                );
            }
            regime(w, GovernmentKind::MerchantRepublic, legacy);
            assert_eq!(
                flat(w, city, Channel::LocalYieldPercent).gold,
                pct.gold + 10
            );
            assert_eq!(
                flat(w, empty, Channel::LocalYieldPercent).gold,
                elsewhere.gold
            );
            regime(w, government("theocracy"), legacy);
            assert_eq!(flat(w, city, Channel::YieldFlat).faith, base.faith + 350);
            assert_eq!(
                amount(w, city, Channel::FaithPurchaseDiscount),
                if legacy { 0 } else { 15 }
            );
            regime(w, government("democracy"), legacy);
            assert_eq!(
                amount(w, city, Channel::PurchaseDiscountPercent),
                if legacy { 0 } else { 15 }
            );
        }
    });
}

#[test]
fn ability_classes_and_attack_roles_are_independent_of_the_legacy_source() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        let unit = |key: &str| r.units.iter().find(|u| u.key == key).unwrap().kind;
        let warrior = spawn(w, A, UnitKind::Warrior, 4);
        let monk = spawn(w, A, unit("warrior_monk"), 6);
        let robot = spawn(w, A, unit("giant_death_robot"), 8);
        let apostle = spawn(w, A, UnitKind::Apostle, 10);
        let strength = |w: &WorldMut<'_>, id: UnitId, attack: bool| {
            let from = w.state().units().get(id).unwrap().plot;
            let to = plot(5);
            c6_sim::combat::evaluate_unit_strength(
                c6_sim::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                id,
                attack,
                AttackMode::Melee,
                None,
                if attack { from } else { to },
                if attack { to } else { from },
            )
        };
        let bonus = |w: &WorldMut<'_>, id, channel| {
            modifiers::unit_bonus(r, w.state(), w.state().units().get(id).unwrap(), channel)
        };
        let base = [warrior, monk, robot].map(|id| strength(w, id, true));
        let defending = strength(w, warrior, false);
        let xp = bonus(w, warrior, Channel::ExperiencePercent);
        let theology = bonus(w, apostle, Channel::TheologicalStrength);
        for legacy in [false, true] {
            regime(w, GovernmentKind::Oligarchy, legacy);
            assert_eq!(strength(w, warrior, false), defending + 4);
            assert_eq!(strength(w, monk, true), base[1] + 4);
            assert_eq!(strength(w, robot, true), base[2]);
            assert_eq!(
                bonus(w, warrior, Channel::ExperiencePercent),
                xp + if legacy { 0 } else { 20 }
            );
            regime(w, government("fascism"), legacy);
            assert_eq!(strength(w, warrior, true), base[0] + 5);
            assert_eq!(strength(w, warrior, false), defending);
            assert_eq!(strength(w, monk, true), base[1]);
            assert_eq!(
                modifiers::sum_i32(
                    r,
                    w.state(),
                    TargetKind::Player,
                    Channel::WearinessPercent,
                    &EvalContext::for_player(A)
                ),
                20
            );
            regime(w, government("theocracy"), legacy);
            assert_eq!(
                bonus(w, apostle, Channel::TheologicalStrength),
                theology + 5
            );
        }
        regime(w, GovernmentKind::DigitalDemocracy, false);
        assert_eq!(strength(w, warrior, true), base[0] - 3);
        assert_eq!(strength(w, warrior, false), defending - 3);
        assert_eq!(strength(w, monk, true), base[1]);
    });
}

#[test]
fn future_governments_distinguish_two_district_bonuses_and_pillaged_specialties() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 18);
        district(w, city, DistrictKind::CommercialHub, 2);
        district(w, city, DistrictKind::Encampment, 4);
        let id = w.state().board().district(plot(4)).unwrap();
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::AnimalHusbandry.index());
        let field = w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot(3))
            .into_iter()
            .find(|&p| p != plot(2) && p != plot(4))
            .unwrap();
        w.set_resource(field, ResourceKind::Horses);
        w.set_improvement(field, c6_core::ImprovementKind::Pasture);
        let supply = |w: &WorldMut<'_>| {
            economy::stockpile::accumulation(r, w.state(), w.state().players().get(A).unwrap())
                [ResourceKind::Horses.index()]
        };
        let base = supply(w);
        assert!(base > 0);
        let pct = flat(w, city, Channel::LocalYieldPercent);
        let fixed = flat(w, city, Channel::YieldFlat);
        let amenities = amount(w, city, Channel::Amenities);
        regime(w, GovernmentKind::CorporateLibertarianism, false);
        assert_eq!(supply(w), base + 1);
        let now = flat(w, city, Channel::LocalYieldPercent);
        assert_eq!(
            (now.production - pct.production, now.science - pct.science),
            (20, -10)
        );
        regime(w, GovernmentKind::DigitalDemocracy, false);
        assert_eq!(supply(w), base);
        assert_eq!(amount(w, city, Channel::Amenities), amenities + 2);
        assert_eq!(
            flat(w, city, Channel::YieldFlat).culture,
            fixed.culture + 400
        );
        w.edit_district(id, |d| d.pillaged = true);
        assert_eq!(
            flat(w, city, Channel::YieldFlat).culture,
            fixed.culture + 200
        );
        regime(w, GovernmentKind::CorporateLibertarianism, false);
        assert_eq!(
            flat(w, city, Channel::LocalYieldPercent).production,
            pct.production + 10
        );
        regime(w, government("synthetic_technocracy"), false);
        assert_eq!(amount(w, city, Channel::ProjectProductionPercent), 30);
        assert_eq!(amount(w, city, Channel::CityPower), 3);
        assert_eq!(
            modifiers::sum_i32(
                r,
                w.state(),
                TargetKind::Player,
                Channel::TourismPercent,
                &EvalContext::for_player(A)
            ),
            -10
        );
    });
}

#[test]
fn government_production_is_an_investment_factor_absent_from_turn_previews() {
    let r = stock_rules();
    for (g, item, base_q8, bonus_q8) in [
        (
            government("fascism"),
            ProductionItem::Unit(UnitKind::Warrior),
            384,
            384,
        ),
        (
            GovernmentKind::MerchantRepublic,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: plot(3),
            },
            256,
            294,
        ),
        (
            GovernmentKind::Autocracy,
            ProductionItem::Wonder {
                kind: c6_core::WonderKind::Pyramids,
                plot: plot(3),
            },
            256,
            281,
        ),
    ] {
        for legacy in [false, true] {
            let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
                let city = found(w, A, 2);
                found(w, B, 18);
                w.set_terrain(plot(3), Terrain::Desert, false);
                regime(w, g, legacy);
                let p = w.player_mut(A).unwrap();
                p.techs.insert(TechKind::Masonry.index());
                p.techs.insert(TechKind::Writing.index());
                p.active_policies_mut().push(c6_core::PolicyKind::Agoge);
                city
            });
            sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
                .unwrap();
            let mut state = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            let before = w.state().cities().get(city).unwrap();
            let cost = economy::city_production_cost_hundredths(r, w.state(), before, item);
            let expected = (((i64::from(cost) * 64 / 25) + base_q8 - 1) / base_q8) as i32;
            assert_eq!(
                economy::production_turns(r, w.state(), before, item, 100),
                Some(expected)
            );
            economy::credit_production(&mut w, city, 100);
            let q = w
                .state()
                .cities()
                .get(city)
                .unwrap()
                .active_order()
                .unwrap();
            let ticks = if legacy {
                base_q8
            } else {
                base_q8 * bonus_q8 / 256
            };
            assert_eq!(
                i64::from(q.progress) * 64 + i64::from(q.fraction),
                ticks * 25,
                "{item:?}, legacy={legacy}"
            );
        }
    }
}
