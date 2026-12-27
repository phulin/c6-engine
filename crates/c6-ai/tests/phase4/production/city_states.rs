use super::*;
use c6_rules::{Channel, GameSpeed, MilitaryFormation, TargetKind};
use c6_sim::{
    UnitOrder,
    modifiers::{self, EvalContext},
};
use c6_state::PlayerKind::{CityState, FreeCities, Major};

fn unit_bonus(w: &WorldMut<'_>, id: CityId, kind: UnitKind) -> i32 {
    let owner = w.state().cities().get(id).unwrap().owner;
    let mut ctx = EvalContext::for_city(owner, id);
    ctx.target_unit_kind = Some(kind);
    modifiers::sum_i32(
        stock_rules().0,
        w.state(),
        TargetKind::City,
        Channel::UnitProductionPercent,
        &ctx,
    )
}

#[test]
fn military_gate_rechecks_current_combat_headcount_and_city_owner() {
    let (_, i) = stock_rules();
    scenario(&[CityState, Major, FreeCities], |w| {
        let home = found(w, A, 3);
        let foreign = found(w, B, 16);
        let free = found(w, C, 21);
        let first = spawn(w, A, i.warrior, 3);
        w.edit_unit(first, |u| u.formation = MilitaryFormation::Army);
        for x in 4..12 {
            spawn(w, A, i.warrior, x);
        }
        spawn(w, A, i.builder, 3);
        spawn(w, A, i.battering_ram, 3);
        assert_eq!(unit_bonus(w, home, i.warrior), 200);
        assert_eq!(unit_bonus(w, home, i.battering_ram), 200);
        assert_eq!(unit_bonus(w, home, i.trader), 0);
        assert_eq!(unit_bonus(w, foreign, i.builder), 0);
        assert_eq!(unit_bonus(w, free, i.warrior), 0);
        w.transfer_city(foreign, A);
        assert_eq!(unit_bonus(w, foreign, i.warrior), 200);
        assert_eq!(unit_bonus(w, foreign, i.builder), 200);
        let tenth = spawn(w, A, i.archer, 13);
        for id in [home, foreign] {
            assert_eq!(unit_bonus(w, id, i.warrior), 0);
            assert_eq!(unit_bonus(w, id, i.battering_ram), 0);
            assert_eq!(unit_bonus(w, id, i.builder), 200);
        }
        w.remove_unit(tenth);
        assert_eq!(unit_bonus(w, foreign, i.warrior), 200);
        w.transfer_city(foreign, C);
        assert_eq!(unit_bonus(w, foreign, i.builder), 0);
        assert_eq!(unit_bonus(w, foreign, i.warrior), 0);
    });
}

#[test]
fn city_penalty_and_candidate_multipliers_apply_once_without_discounting_gold_purchases() {
    let (r, i) = stock_rules();
    let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
        let city = found(w, A, 3);
        found(w, B, 15);
        found(w, C, 20);
        w.player_mut(A).unwrap().set_gold(100000);
        w.edit_city(city, |c| {
            c.worked_plots.clear();
            c.queue.clear()
        });
        w.set_terrain(plot(4), Terrain::Plains, true);
        w.set_terrain(plot(2), Terrain::Coast, false);
        let base = economy::city_yields(r, w.state(), city).production;
        let extra = economy::amenity_modifiers(economy::city_net_amenities(r, w.state(), city)).1;
        w.edit_city(city, |c| c.worked_plots.push(plot(4)));
        // The plains hill adds two raw production; happiness and the
        // inherited penalty share a single yield percentage.
        assert_eq!(
            economy::city_yields(r, w.state(), city).production - base,
            2 * (50 + extra)
        );
        city
    });
    let builder = Train(i.builder);
    {
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.gold_purchase_cost(city, builder), Some(20000));
        assert_eq!(v.production_cost(city, builder), Some(5000));
        let (_, outputs) = v.research_and_production();
        let forecast = outputs[0];
        let rate = i64::from(forecast.yields().production) * 64 / 25;
        for (item, multiplier) in [
            (builder, 3),
            (Train(i.warrior), 3),
            (Train(i.battering_ram), 3),
            (Train(i.trader), 1),
            (Building(i.ancient_walls), 3),
            (Building(i.medieval_walls), 3),
            (Building(i.renaissance_walls), 3),
            (ProductionItem::RepairBuilding(i.ancient_walls), 3),
            (Building(i.monument), 1),
            (
                District {
                    kind: i.harbor,
                    plot: plot(2),
                },
                6,
            ),
            (
                District {
                    kind: i.campus,
                    plot: plot(4),
                },
                1,
            ),
        ] {
            let cost =
                economy::city_production_cost_hundredths(r, sim.state(), forecast.city(), item);
            let ticks = i64::from(cost) * 64 / 25;
            let expected = Some(((ticks + rate * multiplier - 1) / (rate * multiplier)) as i32);
            assert_eq!(forecast.turns(item), expected, "{item:?}");
            assert_eq!(v.production_turns(city, item), expected, "{item:?}");
        }
    }
    set(&mut sim, city, builder);
    assert_eq!(credit(&mut sim, city, 100), None);
    assert_eq!(work(&sim, city), (300, 0));
}

#[test]
fn upgrade_discount_still_requires_the_speed_minimum_and_never_follows_a_transferred_unit() {
    let (_, i) = stock_rules();
    for (speed, price) in [
        (GameSpeed::Online, 500),
        (GameSpeed::Quick, 1000),
        (GameSpeed::Standard, 1500),
        (GameSpeed::Epic, 2000),
        (GameSpeed::Marathon, 4500),
    ] {
        let (mut sim, unit) = scenario_at_speed(&[CityState, Major, FreeCities], speed, |w| {
            for (owner, x) in [(A, 3), (B, 12), (C, 20)] {
                found(w, owner, x);
                let mut p = w.player_mut(owner).unwrap();
                p.set_gold(100000);
                p.insert_tech(i.archery);
            }
            let unit = spawn(w, A, i.slinger, 3);
            w.transfer_unit(unit, B);
            w.move_unit(unit, plot(12));
            let cost = economy::actions::prepare_upgrade(stock_rules().0, w.state(), B, unit)
                .unwrap()
                .gold_cost_hundredths;
            assert!(cost > price);
            let free = spawn(w, C, i.slinger, 20);
            assert_eq!(
                economy::actions::prepare_upgrade(stock_rules().0, w.state(), C, free)
                    .unwrap()
                    .gold_cost_hundredths,
                cost
            );
            w.transfer_unit(unit, A);
            w.move_unit(unit, plot(3));
            w.player_mut(A).unwrap().set_gold(price - 1);
            unit
        });
        let command = Command::Unit(UnitOrder::UpgradeUnit { unit });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.base_upgrade_price(i.slinger), Some(price));
        assert_eq!(view.upgrade_quote(unit), None);
        assert!(sim.validate(A, &command).is_err());
        let mut state = sim.snapshot();
        state
            .world_mut(&mut DeltaLog::new())
            .player_mut(A)
            .unwrap()
            .set_gold(price);
        sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .upgrade_quote(unit),
            Some((i.archer, price))
        );
        sim.execute(A, command).unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().gold, 0);
    }
}

#[test]
fn each_category_gets_one_sixfold_rate_plus_the_independent_harbor_rate() {
    use c6_rules::CityStateCategory::*;
    let (r, i) = stock_rules();
    let pairs = [
        (Scientific, i.campus),
        (Religious, i.holy_site),
        (Trade, i.commercial_hub),
        (Cultural, i.theater_square),
        (Militaristic, i.encampment),
        (Industrial, i.industrial_zone),
    ];
    for (category, favored) in pairs {
        let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
            let city = found(w, A, 3);
            found(w, B, 14);
            found(w, C, 19);
            w.claim_plot_for_city(city, plot(5));
            w.set_terrain(plot(2), Terrain::Coast, false);
            w.edit_city(city, |c| c.queue.clear());
            let mut p = w.player_mut(A).unwrap();
            p.set_city_state(Some(
                c6_rules::CityState::ALL
                    .into_iter()
                    .find(|s| s.category() == category)
                    .unwrap(),
            ));
            for kind in pairs.map(|(_, k)| k).into_iter().chain([i.harbor]) {
                let def = r.district(kind);
                if let Some(tech) = def.prereq_tech {
                    p.insert_tech(tech);
                }
                if let Some(civic) = def.prereq_civic {
                    p.insert_civic(civic);
                }
            }
            city
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let (_, forecasts) = v.research_and_production();
        let forecast = forecasts[0];
        let base = i64::from(forecast.yields().production) * 64 / 25;
        assert!(base > 0);
        // Preference affects the planner, never CanZone. Other standard
        // districts are legal when their own prerequisites and site permit.
        for kind in pairs.map(|(_, k)| k).into_iter().chain([i.harbor]) {
            let item = District {
                kind,
                plot: if kind == i.harbor { plot(2) } else { plot(5) },
            };
            let cost = v.production_cost(city, item).expect("legal district site");
            let rate = if kind == favored || kind == i.harbor {
                6 * base
            } else {
                base
            };
            let expected = Some(((i64::from(cost) * 64 / 25 + rate - 1) / rate) as i32);
            assert_eq!(forecast.turns(item), expected, "{category:?} {item:?}");
            assert_eq!(v.production_turns(city, item), expected);
        }
        assert!(
            v.production_cost(
                city,
                District {
                    kind: i.encampment,
                    plot: plot(4)
                }
            )
            .is_none()
        );
        assert!(
            v.production_cost(
                city,
                District {
                    kind: i.harbor,
                    plot: plot(4)
                }
            )
            .is_none()
        );
        set(
            &mut sim,
            city,
            District {
                kind: favored,
                plot: plot(5),
            },
        );
        assert_eq!(credit(&mut sim, city, 100), None);
        assert_eq!(work(&sim, city), (600, 0));
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(
            v.production_cost(
                city,
                District {
                    kind: i.harbor,
                    plot: plot(2)
                }
            )
            .is_none(),
            "one specialty slot already used"
        );
    }
}

#[test]
fn captured_sites_repair_at_the_current_category_rate_without_a_role_bonus_for_uniques() {
    let (r, i) = stock_rules();
    let replacement = r
        .districts
        .iter()
        .find(|d| d.unique && d.role == c6_rules::DistrictRole::HolySite)
        .unwrap()
        .kind;
    for (kind, expected) in [(i.holy_site, 600), (replacement, 100), (i.campus, 100)] {
        let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
            found(w, A, 3);
            let city = found(w, B, 12);
            found(w, C, 19);
            w.player_mut(A)
                .unwrap()
                .set_city_state(Some(c6_rules::CityState::Jerusalem));
            let rt = SimRuntime::rebuild(w.state());
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                District {
                    kind,
                    plot: plot(13),
                },
            );
            let d = w.state().board().district(plot(13)).unwrap();
            w.transfer_city(city, A);
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(r.district(kind).prereq_tech.unwrap());
            // Isolate the category bonus with an explicit unique unlock.
            if kind == replacement {
                p.unique_districts_mut().insert(kind.index());
            }
            w.edit_district(d, |site| site.pillaged = true);
            city
        });
        let d = sim.state().board().district(plot(13)).unwrap();
        set(&mut sim, city, ProductionItem::RepairDistrict(d));
        assert_eq!(credit(&mut sim, city, 100), None);
        assert_eq!(work(&sim, city), (expected, 0));
    }
}

#[test]
fn commercial_hub_and_harbor_each_multiply_ik_kil_once_in_trade_city_states() {
    let (r, i) = stock_rules();
    let wonder = c6_core::NaturalWonderKind::new(
        r.natural_wonders
            .iter()
            .position(|w| w.name == "Ik-Kil")
            .unwrap() as u16,
    );
    for kind in [i.commercial_hub, i.harbor] {
        let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
            let city = found(w, A, 3);
            found(w, B, 15);
            found(w, C, 20);
            w.set_natural_wonder(plot(5), wonder);
            if kind == i.harbor {
                w.set_terrain(plot(4), Terrain::Coast, false);
            }
            let mut p = w.player_mut(A).unwrap();
            p.set_city_state(Some(c6_rules::CityState::Cahokia));
            p.insert_tech(r.district(kind).prereq_tech.unwrap());
            city
        });
        set(
            &mut sim,
            city,
            District {
                kind,
                plot: plot(4),
            },
        );
        assert_eq!(credit(&mut sim, city, 100), None);
        assert_eq!(work(&sim, city), (900, 0));
    }
}
