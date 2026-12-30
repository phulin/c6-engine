use super::*;
use c6_core::{BuildingKind, DistrictKind, UnitKind};
use c6_rules::{Channel, GameSpeed, MilitaryFormation, TargetKind};
use c6_sim::state::PlayerKind::{CityState, FreeCities, Major};
use c6_sim::{UnitOrder, modifiers::Evaluation};

fn unit_bonus(w: &WorldMut<'_>, id: CityId, kind: UnitKind) -> i32 {
    let owner = w.state().cities().get(id).unwrap().owner;
    let mut ctx = Evaluation::for_city(stock_rules(), w.state(), owner, id);
    ctx.target = Some(kind);
    ctx.sum_i32(TargetKind::City, Channel::UnitProductionPercent)
}

#[test]
fn military_gate_rechecks_current_combat_headcount_and_city_owner() {
    scenario(&[CityState, Major, FreeCities], |w| {
        let home = found(w, A, 3);
        let foreign = found(w, B, 16);
        let free = found(w, C, 21);
        let first = spawn(w, A, UnitKind::Warrior, 3);
        w.edit_unit(first, |u| u.formation = MilitaryFormation::Army);
        for x in 4..12 {
            spawn(w, A, UnitKind::Warrior, x);
        }
        spawn(w, A, UnitKind::Builder, 3);
        spawn(w, A, UnitKind::BatteringRam, 3);
        assert_eq!(unit_bonus(w, home, UnitKind::Warrior), 200);
        assert_eq!(unit_bonus(w, home, UnitKind::BatteringRam), 200);
        assert_eq!(unit_bonus(w, home, UnitKind::Trader), 0);
        assert_eq!(unit_bonus(w, foreign, UnitKind::Builder), 0);
        assert_eq!(unit_bonus(w, free, UnitKind::Warrior), 0);
        w.transfer_city(foreign, A);
        assert_eq!(unit_bonus(w, foreign, UnitKind::Warrior), 200);
        assert_eq!(unit_bonus(w, foreign, UnitKind::Builder), 200);
        let tenth = spawn(w, A, UnitKind::Archer, 13);
        for id in [home, foreign] {
            assert_eq!(unit_bonus(w, id, UnitKind::Warrior), 0);
            assert_eq!(unit_bonus(w, id, UnitKind::BatteringRam), 0);
            assert_eq!(unit_bonus(w, id, UnitKind::Builder), 200);
        }
        w.remove_unit(tenth);
        assert_eq!(unit_bonus(w, foreign, UnitKind::Warrior), 200);
        w.transfer_city(foreign, C);
        assert_eq!(unit_bonus(w, foreign, UnitKind::Builder), 0);
        assert_eq!(unit_bonus(w, foreign, UnitKind::Warrior), 0);
    });
}

#[test]
fn city_penalty_and_candidate_multipliers_apply_once_without_discounting_gold_purchases() {
    let r = stock_rules();
    let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
        let city = found(w, A, 3);
        found(w, B, 15);
        found(w, C, 20);
        w.edit_player(A, |player| player.set_gold(100000));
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
    let builder = Train(UnitKind::Builder);
    {
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.purchase_cost(city, builder, c6_sim::economy::Currency::Gold),
            Some(20000)
        );
        assert_eq!(v.production_cost(city, builder), Some(5000));
        let (_, outputs) = v.income_and_production();
        let forecast = outputs[0];
        let rate = i64::from(forecast.yields().production) * 64 / 25;
        for (item, multiplier) in [
            (builder, 3),
            (Train(UnitKind::Warrior), 3),
            (Train(UnitKind::BatteringRam), 3),
            (Train(UnitKind::Trader), 1),
            (Building(BuildingKind::AncientWalls), 3),
            (Building(BuildingKind::MedievalWalls), 3),
            (Building(BuildingKind::RenaissanceWalls), 3),
            (
                ProductionItem::RepairBuilding(BuildingKind::AncientWalls),
                3,
            ),
            (Building(BuildingKind::Monument), 1),
            (
                District {
                    kind: DistrictKind::Harbor,
                    plot: plot(2),
                },
                6,
            ),
            (
                District {
                    kind: DistrictKind::Campus,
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
                w.edit_player(owner, |p| {
                    p.set_gold(100000);
                });
                w.edit_player_facts(owner, |p| {
                    p.techs.insert(c6_core::TechKind::Archery.index());
                });
            }
            let unit = spawn(w, A, UnitKind::Slinger, 3);
            w.transfer_unit(unit, B);
            w.move_unit(unit, plot(12));
            let cost = economy::actions::prepare_upgrade(stock_rules(), w.state(), B, unit)
                .unwrap()
                .gold_cost_hundredths;
            assert!(cost > price);
            let free = spawn(w, C, UnitKind::Slinger, 20);
            assert_eq!(
                economy::actions::prepare_upgrade(stock_rules(), w.state(), C, free)
                    .unwrap()
                    .gold_cost_hundredths,
                cost
            );
            w.transfer_unit(unit, A);
            w.move_unit(unit, plot(3));
            w.edit_player(A, |player| player.set_gold(price - 1));
            unit
        });
        let command = Command::Unit(UnitOrder::UpgradeUnit { unit });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.base_upgrade_price(UnitKind::Slinger), Some(price));
        assert_eq!(view.upgrade_quote(unit), None);
        assert!(sim.validate(A, &command).is_err());
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_player(A, |player| player.set_gold(price));
        sim = Simulator::from_snapshot(state);
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .upgrade_quote(unit),
            Some((UnitKind::Archer, price))
        );
        sim.execute(A, command).unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().gold, 0);
    }
}

#[test]
fn each_category_gets_one_sixfold_rate_plus_the_independent_harbor_rate() {
    use c6_rules::CityStateCategory::*;
    let r = stock_rules();
    let pairs = [
        (Scientific, DistrictKind::Campus),
        (Religious, DistrictKind::HolySite),
        (Trade, DistrictKind::CommercialHub),
        (Cultural, DistrictKind::TheaterSquare),
        (Militaristic, DistrictKind::Encampment),
        (Industrial, DistrictKind::IndustrialZone),
    ];
    for (category, favored) in pairs {
        let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
            let city = found(w, A, 3);
            found(w, B, 14);
            found(w, C, 19);
            w.claim_plot_for_city(city, plot(5));
            w.set_terrain(plot(2), Terrain::Coast, false);
            w.edit_city(city, |c| c.queue.clear());
            w.edit_player(A, |p| {
                p.city_state = Some(
                    c6_rules::CityState::ALL
                        .into_iter()
                        .find(|s| s.category() == category)
                        .unwrap(),
                );
            });
            w.edit_player_facts(A, |p| {
                for kind in pairs
                    .map(|(_, k)| k)
                    .into_iter()
                    .chain([DistrictKind::Harbor])
                {
                    let def = r.district(kind);
                    if let Some(tech) = def.prereq_tech {
                        p.techs.insert(tech.index());
                    }
                    if let Some(civic) = def.prereq_civic {
                        p.civics.insert(civic.index());
                    }
                }
            });
            city
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let (_, forecasts) = v.income_and_production();
        let forecast = forecasts[0];
        let base = i64::from(forecast.yields().production) * 64 / 25;
        assert!(base > 0);
        // Preference affects the planner, never CanZone. Other standard
        // districts are legal when their own prerequisites and site permit.
        for kind in pairs
            .map(|(_, k)| k)
            .into_iter()
            .chain([DistrictKind::Harbor])
        {
            let item = District {
                kind,
                plot: if kind == DistrictKind::Harbor {
                    plot(2)
                } else {
                    plot(5)
                },
            };
            let cost = v.production_cost(city, item).expect("legal district site");
            let rate = if kind == favored || kind == DistrictKind::Harbor {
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
                    kind: DistrictKind::Encampment,
                    plot: plot(4)
                }
            )
            .is_none()
        );
        assert!(
            v.production_cost(
                city,
                District {
                    kind: DistrictKind::Harbor,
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
                    kind: DistrictKind::Harbor,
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
    let r = stock_rules();
    let replacement = r
        .districts
        .iter()
        .find(|d| d.unique && d.role == c6_rules::DistrictRole::HolySite)
        .unwrap()
        .kind;
    for (kind, expected) in [
        (DistrictKind::HolySite, 600),
        (replacement, 100),
        (DistrictKind::Campus, 100),
    ] {
        let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
            found(w, A, 3);
            let city = found(w, B, 12);
            found(w, C, 19);
            w.edit_player(A, |player| {
                player.city_state = Some(c6_rules::CityState::Jerusalem)
            });
            economy::complete_item(
                w,
                city,
                District {
                    kind,
                    plot: plot(13),
                },
            );
            let d = w.state().board().district(plot(13)).unwrap();
            w.transfer_city(city, A);
            w.edit_player_facts(A, |p| {
                p.techs
                    .insert(r.district(kind).prereq_tech.unwrap().index());
            });
            // Isolate the category bonus with an explicit unique unlock.
            if kind == replacement {
                w.edit_player(A, |p| {
                    p.unique_districts.insert(kind.index());
                });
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
    let r = stock_rules();
    let wonder = c6_core::NaturalWonderKind::new(
        r.natural_wonders
            .iter()
            .position(|w| w.name == "Ik-Kil")
            .unwrap() as u16,
    );
    for kind in [DistrictKind::CommercialHub, DistrictKind::Harbor] {
        let (mut sim, city) = scenario(&[CityState, Major, Major], |w| {
            let city = found(w, A, 3);
            found(w, B, 15);
            found(w, C, 20);
            w.set_natural_wonder(plot(5), wonder);
            if kind == DistrictKind::Harbor {
                w.set_terrain(plot(4), Terrain::Coast, false);
            }
            w.edit_player(A, |p| {
                p.city_state = Some(c6_rules::CityState::Cahokia);
            });
            w.edit_player_facts(A, |p| {
                p.techs
                    .insert(r.district(kind).prereq_tech.unwrap().index());
            });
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
