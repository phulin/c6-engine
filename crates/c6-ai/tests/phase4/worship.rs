use super::*;
use c6_core::{BeliefId, DistrictKind, TechKind, UnitKind};
use c6_core::{BuildingKind, ReligionId};
use c6_rules::{Channel, Era, GovernorPromotion as Title, Leader, TargetKind};
use c6_sim::modifiers::Evaluation;
use c6_sim::state::ProductionItem::{Building, District};

fn title(w: &mut WorldMut<'_>, city: CityId, kind: Title, turns: u8) {
    let g = kind.governor();
    let owner = w.state().cities().get(city).unwrap().owner;
    w.edit_governors(owner, |gov, posts| {
        gov.earned[g as usize] = 1 | kind.bit() | kind.prerequisites();
        posts[g as usize] = city;
        gov.sites.push((g, city, turns));
    });
}

fn temple(w: &mut WorldMut<'_>, city: CityId, x: u32) {
    economy::complete_item(
        w,
        city,
        District {
            kind: DistrictKind::HolySite,
            plot: plot(x),
        },
    );
    w.add_city_building(city, BuildingKind::Shrine);
    w.add_city_building(city, BuildingKind::Temple);
}
fn worship(key: &str) -> BuildingKind {
    stock_rules().belief(belief(key)).worship_building.unwrap()
}
fn establish(w: &mut WorldMut<'_>, key: &str) -> (CityId, ReligionId) {
    let city = found(w, A, 2);
    found(w, B, 18);
    temple(w, city, 3);
    w.edit_player(A, |player| player.set_faith(200_000));
    let prophet = spawn(w, A, UnitKind::GreatProphet, 2);
    let id = c6_sim::progression::religion::apply_found_religion(
        w,
        A,
        prophet,
        city,
        belief("tithe"),
        belief("warrior_monks"),
    );
    w.edit_religion(id, |r| {
        r.worship = Some(belief(key));
        r.enhancer = Some(belief("holy_order"));
    });
    (city, id)
}
fn set_gov(w: &mut WorldMut<'_>, key: &str) {
    let kind = stock_rules()
        .governments
        .iter()
        .find(|g| g.key == key)
        .unwrap()
        .kind;
    w.edit_player(A, |player| player.set_government(kind));
}
fn buy(city: CityId, key: &str) -> Command {
    Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Faith,
        city,
        item: c6_sim::state::ProductionItem::Building(worship(key)),
    })
}
fn train(city: CityId, unit: UnitKind) -> Command {
    Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Faith,
        city,
        item: c6_sim::state::ProductionItem::Unit(unit),
    })
}

#[test]
fn worship_is_selected_by_majority_and_credit_does_not_survive_purchase() {
    let mosque = worship("mosque");
    let (mut sim, (city, _)) = scenario(&[PlayerKind::Major; 2], |w| establish(w, "mosque"));
    let item = Building(mosque);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(mosque),
            c6_sim::economy::Currency::Faith
        ),
        Some(38_000)
    );
    assert_eq!(
        view.purchase_cost(city, item, c6_sim::economy::Currency::Gold),
        None
    );
    assert!(sim.validate(A, &buy(city, "pagoda")).is_err());
    sim.execute(A, buy(city, "mosque")).unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().faith, 162_000);
    let c = sim.state().cities().get(city).unwrap();
    assert!(c.queue.is_empty() && c.suspended.is_empty() && c.has_operating_building(mosque));
    assert!(sim.validate(A, &buy(city, "mosque")).is_err());
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_religion(c.majority_religion().unwrap(), |r| {
            r.worship = Some(belief("pagoda"))
        });
    assert!(
        Simulator::from_snapshot(s)
            .validate(A, &buy(city, "pagoda"))
            .is_err()
    );
}

#[test]
fn mosque_charges_stack_with_founder_discount_and_religious_placement_is_atomic() {
    let r = stock_rules();
    let guru = r.units.iter().find(|d| d.key == "guru").unwrap().kind;
    let (mut sim, (city, rel)) = scenario(&[PlayerKind::Major; 2], |w| {
        let result = establish(w, "mosque");
        set_gov(w, "theocracy");
        result
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(UnitKind::Missionary),
            c6_sim::economy::Currency::Faith
        ),
        Some(8000)
    );
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(UnitKind::Apostle),
            c6_sim::economy::Currency::Faith
        ),
        Some(22000)
    );
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(guru),
            c6_sim::economy::Currency::Faith
        ),
        Some(20000)
    );
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(worship("mosque")),
            c6_sim::economy::Currency::Faith
        ),
        Some(32000)
    );
    sim.execute(A, buy(city, "mosque")).unwrap();
    for (unit, x) in [(UnitKind::Missionary, 3), (UnitKind::Apostle, 2)] {
        sim.execute(A, train(city, unit)).unwrap();
        let u = sim
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == unit)
            .unwrap()
            .1;
        assert_eq!((u.plot, u.charges, u.religion), (plot(x), 4, Some(rel)));
    }
    let mut sim = crate::pacts::reload(&sim, A, 3);
    let before = sim.snapshot();
    assert_eq!(
        PlayerView::from_simulator(&sim, A).unwrap().purchase_cost(
            city,
            c6_sim::state::ProductionItem::Unit(guru),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
    assert!(sim.execute(A, train(city, guru)).is_err());
    assert_eq!(sim.state(), &before);
}

#[test]
fn saladin_discount_follows_his_faith_abroad_but_the_yield_percent_stays_home() {
    let r = stock_rules();
    let (mut sim, (home, foreign)) = scenario(&[PlayerKind::Major; 2], |w| {
        let (home, id) = establish(w, "pagoda");
        w.edit_player_facts(A, |facts| facts.leader = Some(Leader::Saladin));
        let foreign = w.state().players().get(B).unwrap().capital;
        temple(w, foreign, 17);
        w.edit_city(foreign, |c| c.add_religion_pressure(id, 500));
        found(w, B, 8);
        found(w, B, 13);
        w.edit_player(B, |player| player.set_faith(10_000));
        (home, foreign)
    });
    let kind = worship("pagoda");
    for (actor, city) in [(A, home), (B, foreign)] {
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::Building(kind),
                c6_sim::economy::Currency::Faith
            ),
            Some(3500)
        );
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::Unit(UnitKind::Missionary),
                c6_sim::economy::Currency::Faith
            ),
            Some(if actor == A { 10500 } else { 15000 })
        );
    }
    sim.execute(A, buy(home, "pagoda")).unwrap();
    let mut sim = crate::pacts::reload(&sim, B, 3);
    sim.execute(B, buy(foreign, "pagoda")).unwrap();
    for (actor, city, n) in [(A, home, 10), (B, foreign, 0)] {
        let ctx = Evaluation::for_city(r, sim.state(), actor, city);
        let y = ctx.sum_yields(TargetKind::City, Channel::LocalYieldPercent);
        assert_eq!((y.faith, y.science, y.culture), (n, n, n));
        assert_eq!(ctx.sum_i32(TargetKind::City, Channel::DiplomaticFavor), 1);
    }
}

#[test]
fn dar_e_mehr_uses_world_era_at_completion_and_preserves_age_on_transfer() {
    let r = stock_rules();
    let (mut sim, (city, _)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_world_era(Era::Classical);
        establish(w, "dar_e_mehr")
    });
    sim.execute(A, buy(city, "dar_e_mehr")).unwrap();
    let sim = crate::pacts::reload(&sim, A, 2);
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let before = economy::city_yields(r, &s, city).faith;
    s.world_mut(&mut context).set_world_era(Era::Renaissance);
    assert_eq!(economy::city_yields(r, &s, city).faith - before, 200);
    s.world_mut(&mut context).transfer_city(city, B);
    assert!(
        s.cities()
            .get(city)
            .unwrap()
            .building_eras
            .contains(&(worship("dar_e_mehr"), Era::Classical))
    );
    let after = economy::city_yields(r, &s, city).faith;
    s.world_mut(&mut context).set_world_era(Era::Industrial);
    assert_eq!(economy::city_yields(r, &s, city).faith - after, 100);
}

#[test]
fn moksha_faith_uses_completed_specialties_and_only_new_non_wonder_buildings() {
    let r = stock_rules();
    let (mut sim, (city, _)) = scenario(&[PlayerKind::Major; 2], |w| {
        let pair = establish(w, "mosque");
        let before = economy::city_yields(r, w.state(), pair.0).faith;
        title(w, pair.0, Title::CitadelOfGod, 5);
        assert_eq!(
            economy::city_yields(r, w.state(), pair.0).faith - before,
            200
        );
        pair
    });
    sim.execute(A, buy(city, "mosque")).unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().faith,
        200_000 - 38_000 + 4_750
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let before = w.state().players().get(A).unwrap().faith;
    w.pillage_building(city, BuildingKind::Temple);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::RepairBuilding(BuildingKind::Temple),
    );
    let kind = r
        .wonders
        .iter()
        .find(|w| w.key == "mont_st_michel")
        .unwrap()
        .kind;
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::Wonder {
            kind,
            plot: plot(1),
        },
    );
    assert_eq!(w.state().players().get(A).unwrap().faith, before);
}

#[test]
fn warrior_monk_inherits_faith_and_patron_saint_waits_for_earned_promotion() {
    let r = stock_rules();
    let (mut sim, (city, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
        let pair = establish(w, "mosque");
        title(w, pair.0, Title::PatronSaint, 5);
        pair
    });
    let monk = r
        .units
        .iter()
        .find(|u| u.key == "warrior_monk")
        .unwrap()
        .kind;
    sim.execute(A, train(city, monk)).unwrap();
    let (id, u) = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == monk)
        .unwrap();
    assert_eq!(
        (u.religion, u.plot, u.can_promote()),
        (Some(faith), plot(3), false)
    );
    assert_eq!(sim.state().unit_grants(id).stored_promotions, 1);
    super::pilgrimage::next(&mut sim, A);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(id, |u| u.xp = u.xp_for_next_level());
    let mut sim = Simulator::from_snapshot(s);
    let promotion = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .iter_legal_promotions(id)
        .collect::<Vec<_>>()[0];
    sim.execute(
        A,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: id,
            promotion,
        }),
    )
    .unwrap();
    let u = sim.state().units().get(id).unwrap();
    assert_eq!((u.xp, u.level, u.can_promote()), (45, 1, true));
    assert_eq!(sim.state().unit_grants(id).stored_promotions, 0);
}

#[test]
fn district_purchase_requires_establishment_and_quotes_current_cost_on_reserved_site() {
    let r = stock_rules();
    let item = District {
        kind: DistrictKind::Campus,
        plot: plot(3),
    };
    for (gold, title_kind, gov) in [
        (false, Title::DivineArchitect, "theocracy"),
        (true, Title::Contractor, "democracy"),
    ] {
        let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Writing.index()));
            w.edit_player(A, |player| player.set_gold(200000));
            w.edit_player(A, |player| player.set_faith(200000));
            set_gov(w, gov);
            title(w, city, title_kind, 4);
            city
        });
        let faith = Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Faith,
            city,
            item: c6_sim::state::ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: plot(3),
            },
        });
        let cash = Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item,
        });
        assert!(sim.validate(A, &faith).is_err() && sim.validate(A, &cash).is_err());
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        )
        .unwrap();
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let did = w.state().board().district(plot(3)).unwrap();
        let original = w.state().districts().get(did).unwrap().construction_cost;
        w.edit_governors(A, |g, _| g.sites[0].2 = 5);
        for t in &r.techs[..16] {
            w.edit_player_facts(A, |facts| facts.techs.insert(t.kind.index()));
        }
        // BuildQueue uses the city's first Campus even on an alternate
        // owned plot. Gold and Faith use the current player cost instead.
        assert_eq!(original, 58);
        let quote = |plot| {
            economy::production_cost_hundredths(
                r,
                w.state(),
                A,
                District {
                    kind: DistrictKind::Campus,
                    plot,
                },
            )
        };
        assert_eq!(quote(plot(3)), 5800);
        assert_eq!(quote(plot(1)), 5800);
        // A player-only query has no city reservation. At 20% progress
        // the Campus costs 54 + floor(54 * 9 * 20 / 100) = 151.
        assert_eq!(quote(PlotId::NONE), 15100);
        // An improvement after placement changes the best job. Buying
        // the existing site runs PreCreateDistrict again in both currencies.
        let old = w.state().cities().get(city).unwrap().worked_plots[0];
        let better = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .territory
            .iter()
            .copied()
            .find(|&p| p != old && !w.state().board().has_structure(p))
            .unwrap();
        w.set_improvement(better, c6_core::ImprovementKind::Farm);
        assert_eq!(w.state().cities().get(city).unwrap().worked_plots, [old]);
        let price = if gold { 51000 } else { 25500 };
        let mut sim = Simulator::from_snapshot(s);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: plot(3)
                },
                c6_sim::economy::Currency::Faith
            ),
            (!gold).then_some(price)
        );
        assert_eq!(
            view.purchase_cost(city, item, c6_sim::economy::Currency::Gold),
            gold.then_some(price)
        );
        assert_eq!(
            view.purchase_cost(
                city,
                c6_sim::state::ProductionItem::District {
                    kind: DistrictKind::Campus,
                    plot: PlotId::NONE
                },
                c6_sim::economy::Currency::Faith
            ),
            None
        );
        let cmd = if gold { cash } else { faith };
        sim.execute(A, cmd.clone()).unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(
            (p.gold, p.faith),
            if gold {
                (200000 - price, 200000)
            } else {
                (200000, 200000 - price)
            }
        );
        assert!(sim.state().districts().get(did).unwrap().completed);
        assert_eq!(
            sim.state().cities().get(city).unwrap().worked_plots,
            [better]
        );
        assert!(sim.state().cities().get(city).unwrap().queue.is_empty());
        assert!(sim.validate(A, &cmd).is_err());
    }
}

#[test]
fn citadel_prevents_both_foreign_gain_and_founder_loss_in_theological_combat() {
    let (mut sim, (near, attacker, defender)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let near = found(w, B, 10);
        found(w, B, 20);
        let first = w.insert_religion(c6_sim::state::Religion {
            id: c6_core::ReligionId::NONE,
            founder: A,
            holy_city: home,
            founder_belief: BeliefId::Tithe,
            follower_belief: BeliefId::WorkEthic,
            worship: None,
            enhancer: None,
        });
        let second = w.insert_religion(c6_sim::state::Religion {
            id: c6_core::ReligionId::NONE,
            founder: B,
            holy_city: near,
            founder_belief: belief("pilgrimage"),
            follower_belief: BeliefId::ChoralMusic,
            worship: None,
            enhancer: None,
        });
        let attacker = spawn(w, A, UnitKind::Apostle, 7);
        let defender = spawn(w, B, UnitKind::Missionary, 8);

        title(w, near, Title::CitadelOfGod, 5);
        w.edit_unit(attacker, |u| u.religion = Some(first));
        w.edit_unit(defender, |u| {
            u.religion = Some(second);
            u.hp = 1;
        });
        (near, attacker, defender)
    });
    let before = sim.state().cities().get(near).unwrap().faiths.clone();
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Theological,
            plot: plot(8),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(defender).is_none());
    assert_eq!(sim.state().cities().get(near).unwrap().faiths, before);
}

#[test]
fn citadel_of_god_uses_scaled_whole_building_production_even_on_purchase() {
    let (mut sim, city) =
        scenario_at_speed(&[PlayerKind::Major; 2], c6_rules::GameSpeed::Quick, |w| {
            let city = found(w, A, 3);
            found(w, B, 18);
            title(w, city, Title::CitadelOfGod, 5);
            w.edit_player_facts(A, |p| {
                p.techs.insert(TechKind::Pottery.index());
            });
            w.edit_player(A, |p| {
                p.set_gold(20_000);
                p.set_faith(0);
            });
            city
        });
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item: c6_sim::state::ProductionItem::Building(BuildingKind::Granary),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().faith, 43 * 25);
}

#[test]
fn purchasing_another_district_interrupts_the_active_site_but_keeps_its_work() {
    let r = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        w.edit_city(city, |c| c.population = 4);
        title(w, city, Title::Contractor, 5);
        w.edit_player_facts(A, |p| {
            p.techs.insert(TechKind::Writing.index());
            p.techs.insert(
                r.district(DistrictKind::HolySite)
                    .prereq_tech
                    .unwrap()
                    .index(),
            );
        });
        w.edit_player(A, |p| {
            p.set_gold(200000);
        });
        city
    });
    let item = District {
        kind: DistrictKind::Campus,
        plot: plot(3),
    };
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assert_eq!(economy::credit_production(&mut w, city, 1350), None);
    let mut sim = Simulator::from_snapshot(s);
    let other = District {
        kind: DistrictKind::HolySite,
        plot: plot(1),
    };
    sim.execute(
        A,
        Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city,
            item: other,
        }),
    )
    .unwrap();
    assert!(sim.state().cities().get(city).unwrap().queue.is_empty());
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }),
    )
    .unwrap();
    let active = sim
        .state()
        .cities()
        .get(city)
        .unwrap()
        .active_order()
        .unwrap();
    assert_eq!(active.progress, 1350);
}

#[path = "faith/suguba.rs"]
mod suguba;
