use c6_core::{BuildingKind, DistrictKind, UnitKind, WonderKind};
#[path = "apostles.rs"]
mod apostles;
#[path = "faith/duel.rs"]
mod duel;
#[path = "faith/identities.rs"]
mod identities;
#[path = "faith/pilgrimage.rs"]
mod pilgrimage;
#[path = "worship.rs"]
mod worship;
use super::*;
use c6_core::BeliefId;
use c6_sim::state::ProductionItem;
use c6_sim::{CityOrder, CombatOrder, MovementOrder, ReligionOrder};

fn belief(key: &str) -> BeliefId {
    stock_rules()
        .beliefs
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .id
}

#[test]
fn pantheon_grants_one_free_unit_without_charging_population() {
    let r = stock_rules();
    assert_eq!(r.beliefs.len(), 59);
    for (belief, kind) in [
        (BeliefId::ReligiousSettlements, UnitKind::Settler),
        (BeliefId::FertilityRites, UnitKind::Builder),
    ] {
        let (mut sim, home) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            w.edit_city(city, |c| c.population = 3);
            w.player_mut(A).unwrap().set_faith(5000);
            city
        });
        let report = sim
            .execute_with_notices(
                A,
                Command::Religion(ReligionOrder::FoundPantheon { belief }),
            )
            .unwrap();
        assert!(
            report

                .iter()
                .any(|e| matches!(e, c6_sim::Notice::CityReligion(row)
            if row.city == home && row.change == c6_sim::state::reports::CityReligionChange::Pantheon))
        );
        assert_eq!(sim.state().cities().get(home).unwrap().population, 3);
        assert_eq!(
            sim.state()
                .units()
                .iter()
                .filter(|(_, u)| u.kind == kind && u.owner == A)
                .count(),
            1
        );
        assert!(
            sim.execute(
                A,
                Command::Religion(ReligionOrder::FoundPantheon { belief })
            )
            .is_err()
        );
    }
}

#[test]
fn evangelization_controls_worship_and_faith_purchases() {
    let r = stock_rules();
    let (mut sim, (home, prophet)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 18);
        economy::complete_item(
            w,
            home,
            ProductionItem::District {
                kind: DistrictKind::HolySite,
                plot: plot(3),
            },
        );
        w.set_terrain(plot(4), Terrain::Mountain, false);
        w.add_city_building(home, BuildingKind::Shrine);
        w.add_city_building(home, BuildingKind::Temple);
        w.player_mut(A).unwrap().set_faith(100_000);
        w.player_mut(A).unwrap().pantheon = Some(BeliefId::GodOfCraftsmen);
        (home, spawn(w, A, UnitKind::GreatProphet, 3))
    });
    let before = economy::city_yields(r, sim.state(), home);
    let report = sim
        .execute_with_notices(
            A,
            Command::Religion(ReligionOrder::FoundReligion {
                prophet,
                founder_belief: BeliefId::Tithe,
                follower_belief: BeliefId::WorkEthic,
            }),
        )
        .unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 3);
    use c6_sim::state::reports::CityReligionChange::{Followers, Religion};
    let faith = sim.state().players().get(A).unwrap().religion;
    let updates = report
        .iter()
        .filter_map(|event| match event {
            c6_sim::Notice::CityReligion(row) => {
                assert_eq!(row.city, home);
                Some(row.change)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    // Founding changes followers. Each belief then refreshes all cities,
    // but the issuer receives only the reports for their own city.
    assert_eq!(
        updates,
        [Religion(faith), Followers, Religion(faith), Religion(faith)]
    );
    let after = economy::city_yields(r, sim.state(), home);
    assert!(after.production > before.production);
    let mosque = ProductionItem::Building(r.belief(belief("mosque")).worship_building.unwrap());
    assert!(economy::can_produce(r, sim.state(), home, mosque).is_err());
    for key in ["mosque", "holy_order"] {
        sim.execute(
            A,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Faith,
                city: home,
                item: c6_sim::state::ProductionItem::Unit(UnitKind::Apostle),
            }),
        )
        .unwrap();
        pilgrimage::next(&mut sim, A);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let apostle = view
            .owned_units()
            .find(|(_, u)| u.kind == UnitKind::Apostle)
            .unwrap()
            .0;
        let available = sim
            .rules()
            .beliefs
            .iter()
            .map(|b| b.id)
            .filter(|&id| {
                c6_sim::progression::religion::can_evangelize(
                    sim.rules(),
                    sim.state(),
                    A,
                    apostle,
                    id,
                )
                .is_ok()
            })
            .collect::<Vec<_>>();
        assert!(available.contains(&belief(key)));
        assert_eq!(available.contains(&belief("cathedral")), key == "mosque");
        sim.execute(
            A,
            Command::Religion(ReligionOrder::EvangelizeBelief {
                apostle,
                belief: belief(key),
            }),
        )
        .unwrap();
        assert!(sim.state().units().get(apostle).is_none());
    }
    economy::can_produce(r, sim.state(), home, mosque).unwrap();
    let other = ProductionItem::Building(r.belief(belief("wat")).worship_building.unwrap());
    assert!(economy::can_produce(r, sim.state(), home, other).is_err());
    assert_eq!(
        economy::faith_purchase_cost_hundredths(r, sim.state(), home, UnitKind::Missionary),
        Ok(10500)
    );
    let restored: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert_eq!(&restored, sim.state());
}

#[test]
fn theological_combat_uses_faith_affiliation_without_requiring_war() {
    let r = stock_rules();
    let debater = r
        .promotions
        .iter()
        .find(|d| d.key == "debater")
        .unwrap()
        .kind;
    let (mut sim, (attacker, defender, near, far, first, second)) =
        scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let near = found(w, B, 10);
            let far = found(w, B, 20);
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
            let friend = spawn(w, B, UnitKind::Apostle, 6);
            w.edit_unit(attacker, |u| {
                u.religion = Some(first);
                u.promotions.insert(debater.index());
            });
            w.edit_unit(defender, |u| {
                u.religion = Some(second);
                u.hp = 5;
            });
            w.edit_unit(friend, |u| u.religion = Some(first));
            (attacker, defender, near, far, first, second)
        });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let attacks = view.iter_legal_attacks(attacker).collect::<Vec<_>>();
    assert_eq!(attacks.len(), 1);
    assert_eq!(attacks[0].mode, AttackMode::Theological);
    assert_eq!(attacks[0].forecast.attacker_strength, 130);
    assert_eq!(attacks[0].target_plot, plot(8));
    assert!(attacks[0].forecast.attacker_damage > 0);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Theological,
            plot: plot(8),
        }),
    )
    .unwrap();
    let state = sim.state();
    assert!(!state.is_at_war(A, B));
    assert!(state.units().get(defender).is_none());
    assert_eq!(state.units().get(attacker).unwrap().plot, plot(8));
    assert!(
        state
            .cities()
            .get(far)
            .unwrap()
            .faiths
            .iter()
            .all(|e| e.religion.is_none())
    );
    let c = state.cities().get(near).unwrap();
    assert_eq!(c.pressure_q8(first), 250 * 256);
    assert_eq!(c.pressure_q8(second), 0);
    assert_eq!(c.majority_religion(), Some(first));
}

#[test]
fn every_belief_has_an_effect_or_a_worship_building() {
    for d in &stock_rules().beliefs {
        assert!(
            !d.modifiers.is_empty() || d.worship_building.is_some() || d.free_unit.is_some(),
            "{}",
            d.key
        );
    }
}

#[test]
fn faith_building_purchase_checks_majority_and_prerequisites_and_charges_once() {
    let r = stock_rules();
    let (mut sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 14);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: plot(4),
            },
        );
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(c6_core::TechKind::Writing.index());
        w.player_mut(A).unwrap().set_faith(100_000);
        let prophet = spawn(w, A, UnitKind::GreatProphet, 3);
        c6_sim::progression::religion::apply_found_religion(
            w,
            A,
            prophet,
            city,
            belief("stewardship"),
            belief("jesuit_education"),
        );
        city
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(BuildingKind::Monument),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
    assert_eq!(
        view.purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(BuildingKind::University),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
    let cost = view
        .purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(BuildingKind::Library),
            c6_sim::economy::Currency::Faith,
        )
        .unwrap();
    assert_eq!(
        cost,
        200 * i64::from(r.building(BuildingKind::Library).cost)
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B).unwrap().purchase_cost(
            city,
            c6_sim::state::ProductionItem::Building(BuildingKind::Library),
            c6_sim::economy::Currency::Faith
        ),
        None
    );
    let order = Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Faith,
        city,
        item: c6_sim::state::ProductionItem::Building(BuildingKind::Library),
    });
    sim.execute(A, order.clone()).unwrap();
    assert!(sim.execute(A, order).is_err());
    assert_eq!(sim.state().players().get(A).unwrap().faith, 100_000 - cost);
    assert!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(BuildingKind::Library)
    );
}

#[test]
fn initiation_rites_apply_on_direct_and_queued_camp_entry() {
    for queued in [false, true] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 18);
            w.claim_pantheon(A, belief("initiation_rites"));
            w.place_camp(plot(6), 1);
            let unit = spawn(w, A, UnitKind::Warrior, 5);
            w.edit_unit(unit, |u| u.hp = 27);
            unit
        });
        let faith = sim.state().players().get(A).unwrap().faith;
        sim.execute(
            A,
            if queued {
                Command::Movement(MovementOrder::MoveTo {
                    unit,
                    destination: plot(6),
                })
            } else {
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(6) })
            },
        )
        .unwrap();
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.faith, faith + 5000);
        assert_eq!(sim.state().units().get(unit).unwrap().hp, 100);
        assert!(
            p.civic_boosts
                .contains(c6_core::CivicKind::MilitaryTradition.index())
        );
    }
}

#[test]
fn religious_unity_rewards_a_city_state_only_once_even_after_reload() {
    let (mut sim, (first, second, minor)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            let home = found(w, A, 2);
            found(w, B, 11);
            let minor = found(w, C, 19);
            let prophet = spawn(w, A, UnitKind::GreatProphet, 2);
            let religion = c6_sim::progression::religion::apply_found_religion(
                w,
                A,
                prophet,
                home,
                belief("religious_unity"),
                belief("work_ethic"),
            );
            let first = spawn(w, A, UnitKind::Missionary, 20);
            let second = spawn(w, A, UnitKind::Missionary, 18);
            for unit in [first, second] {
                w.edit_unit(unit, |u| u.religion = Some(religion));
            }
            (first, second, minor)
        },
    );
    // The missionary made first contact before any conversion reward.
    assert_eq!(sim.state().diplomacy().get(A, C).envoys_sent, 1);
    sim.execute(
        A,
        Command::Religion(ReligionOrder::SpreadReligion { unit: first }),
    )
    .unwrap();
    assert_eq!(sim.state().diplomacy().get(A, C).envoys_sent, 2);
    let mut state: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // Lose the majority without erasing the religion's prior initiation.
    w.edit_city(minor, |c| {
        c.add_religion_pressure(c6_core::ReligionId::NONE, 200)
    });
    assert!(
        w.state()
            .cities()
            .get(minor)
            .unwrap()
            .majority_religion()
            .is_none()
    );
    w.move_unit(first, plot(21));
    w.move_unit(second, plot(20));
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        A,
        Command::Religion(ReligionOrder::SpreadReligion { unit: second }),
    )
    .unwrap();
    assert_eq!(sim.state().diplomacy().get(A, C).envoys_sent, 2);
}

#[test]
fn martyr_relic_uses_a_venue_and_reliquaries_scales_its_output() {
    let r = stock_rules();
    let (mut sim, (attacker, defender, capital)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let capital = found(w, B, 19);
        let religion =
            |w: &mut WorldMut<'_>, founder, holy_city, founder_belief, follower_belief| {
                w.insert_religion(c6_sim::state::Religion {
                    id: c6_core::ReligionId::NONE,
                    founder,
                    holy_city,
                    founder_belief,
                    follower_belief,
                    worship: None,
                    enhancer: None,
                })
            };
        let first = religion(w, A, home, BeliefId::Tithe, BeliefId::WorkEthic);
        let second = religion(w, B, capital, belief("pilgrimage"), belief("reliquaries"));
        let attacker = spawn(w, A, UnitKind::Apostle, 7);
        let defender = spawn(w, B, UnitKind::Apostle, 8);
        w.edit_unit(attacker, |u| u.religion = Some(first));
        let martyr = r
            .promotions
            .iter()
            .find(|p| p.key == "martyr")
            .unwrap()
            .kind;
        w.edit_unit(defender, |u| {
            u.religion = Some(second);
            u.hp = 1;
            u.promotions.insert(martyr.index());
        });
        w.add_city_building(capital, BuildingKind::Temple);
        (attacker, defender, capital)
    });
    let basil = r
        .wonders
        .iter()
        .find(|d| d.key == "st_basils_cathedral")
        .unwrap()
        .kind;
    let mut branch = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = branch.world_mut(&mut context);
    w.complete_wonder(basil, capital, plot(18));
    c6_sim::visibility::refresh_all(&mut w);
    let mut branch = Simulator::from_snapshot(branch);
    branch
        .execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode: AttackMode::Theological,
                plot: plot(8),
            }),
        )
        .unwrap();
    let city = branch.state().cities().get(capital).unwrap();
    assert_eq!(
        city.works[0].slot.venue,
        c6_sim::state::works::Venue::Wonder(basil)
    );
    let (y, t) = c6_sim::progression::works::owner_output(r, branch.state(), city);
    assert_eq!((y.faith, t), (1200, 32));
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Theological,
            plot: plot(8),
        }),
    )
    .unwrap();
    let city = sim.state().cities().get(capital).unwrap();
    assert_eq!(city.works.len(), 1);
    assert_eq!(city.works[0].creator, defender);
    assert_eq!(city.works[0].kind, c6_rules::WorkKind::Relic);
    let (y, t) = c6_sim::progression::works::owner_output(r, sim.state(), city);
    assert_eq!((y.faith, t), (1200, 24));
}

#[test]
fn founder_income_counts_converted_cities_followers_and_completed_districts() {
    use c6_core::{DistrictId, ReligionId, Yields};
    use c6_rules::{Channel, TargetKind};
    use c6_sim::modifiers::Evaluation;
    let r = stock_rules();
    for (key, expected) in [
        ("stewardship", Yields::whole(0, 0, 1, 2, 0, 0)),
        ("tithe", Yields::whole(0, 0, 6, 0, 0, 0)),
        ("sacred_places", Yields::whole(0, 0, 2, 2, 2, 2)),
        ("world_church", Yields::whole(0, 0, 0, 0, 2, 0)),
    ] {
        let (sim, damaged) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            let foreign = found(w, B, 11);
            let other = found(w, B, 19);
            let rel = w.insert_religion(c6_sim::state::Religion {
                id: ReligionId::NONE,
                founder: A,
                holy_city: home,
                founder_belief: belief(key),
                follower_belief: BeliefId::ChoralMusic,
                worship: None,
                enhancer: None,
            });
            w.edit_city(home, |c| c.population = 3);
            w.edit_city(foreign, |c| {
                c.population = 6;
                c.add_religion_pressure(rel, 200);
            });
            w.complete_wonder(WonderKind::Pyramids, home, plot(2));
            w.complete_wonder(WonderKind::Stonehenge, home, plot(4));
            let mut add = |city, kind, x, completed, pillaged| {
                w.insert_district(c6_sim::state::District {
                    id: DistrictId::NONE,
                    city,
                    kind,
                    plot: plot(x),
                    completed,
                    pillaged,
                    hp: 100,
                    max_hp: 100,
                    outer_hp: 0,
                    outer_max_hp: 0,
                    construction_cost: 0,
                    suspended_progress: 0,
                    suspended_fraction: 0,
                    repair_air_slots: 0,
                    extra_regional_range: 0,
                    extra_regional_production: 0,
                    extra_regional_entertainment: 0,
                    strikes_remaining: 0,
                    last_damage_turn: None,
                })
            };
            add(foreign, DistrictKind::Campus, 10, true, false);
            add(foreign, DistrictKind::CommercialHub, 12, true, false);
            add(other, DistrictKind::Campus, 18, true, false);
            add(home, DistrictKind::CommercialHub, 1, false, false);
            add(home, DistrictKind::Campus, 5, true, true)
        });
        let income =
            |s| Evaluation::for_player(r, s, A).sum_yields(TargetKind::Player, Channel::YieldFlat);
        assert_eq!(income(sim.state()), expected, "{key}");
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_district(damaged, |d| d.pillaged = false);
        assert_eq!(income(&state), expected, "{key} after repair");
    }
}
#[path = "faith/beliefs.rs"]
mod beliefs;
#[path = "faith/moments.rs"]
mod moments;
#[path = "faith/pressure.rs"]
mod pressure;
#[path = "faith/spread.rs"]
mod spread;
