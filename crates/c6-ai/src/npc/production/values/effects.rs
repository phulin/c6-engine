//! XP2 GameEffectAnalyzer evaluates the prospective modifier separately from
//! base yields. Each subject contributes an integer ExpectedBonusValue before
//! the next subject is visited, including unworked tiles.
use super::*;
use c6_core::Q8;
use c6_core::Yields;
use c6_rules::{
    BuildingDef, Channel, Domain, Feature, ModifierDef, ModifierOp, Predicate, TargetKind,
    training::TrainingFlags,
};

fn formation_bonus(unit: i32, percentage: i32, corps: bool, army: bool) -> i32 {
    let amount = ((i64::from(unit) * i64::from(Q8::ticks_i32(percentage))) >> 8) as i32;
    if !army && !corps {
        Q8::floor_whole(amount / 2)
    } else {
        Q8::floor_whole(amount) * (i32::from(corps) + i32::from(army))
    }
}

impl Evaluation<'_> {
    fn plot_effect(&self, yield_change: Yields, turn: i32) -> i32 {
        // AdjustPlotYield discounts before applying the 50% utilization
        // factor. Distinct modifiers on a shared tile truncate individually.
        let y = yield_change;
        [y.food, y.production, y.science, y.culture, y.faith, y.gold]
            .into_iter()
            .enumerate()
            .filter(|(_, x)| *x != 0)
            .map(|(i, x)| {
                Q8::floor_whole(self.stream(Q8::ticks_i32(x), turn) >> if i == 5 { 2 } else { 1 })
            })
            .sum()
    }

    fn training(&self, building: &BuildingDef, turn: i32) -> i32 {
        // CityTrainedUnits visits the city once, even for an empty army.
        // AdjustUnitXp normalizes the XP percentage as gold, then scales
        // that rate by city production, with no specific trained unit.
        let Some(t) = building.training else { return 0 };
        let mut flags = TrainingFlags::default();
        flags.insert(t);
        let rate = (Q8::ticks_i32(flags.xp_bonus())) / 2;
        let base = Q8::ticks_i32(self.production);
        Q8::floor_whole(self.stream((base * rate) >> 8, turn))
    }

    fn best_unit(&self, domain: Domain) -> i32 {
        self.v
            .rules()
            .units
            .iter()
            .filter(|u| {
                u.domain == domain
                    && u.is_combat()
                    && self
                        .v
                        .production_cost(self.c.id, ProductionItem::Unit(u.kind))
                        .is_some()
            })
            .filter_map(|u| Some((self.military.city_rank(self.v, self.c.id, u)?, u)))
            .max_by_key(|(rank, _)| *rank)
            .and_then(|(_, u)| self.unit(u.kind))
            .unwrap_or(0)
    }

    pub(super) fn formation_value(&self, effects: &[ModifierDef]) -> i32 {
        effects
            .iter()
            .filter_map(|m| {
                let (
                    Channel::FormationDiscount,
                    Predicate::UnitDomain(domain),
                    ModifierOp::AddPercent(percent),
                ) = (m.channel, &m.predicate, &m.op)
                else {
                    return None;
                };
                let unlocked = |rank| {
                    c6_sim::combat::formations::unlocked(
                        self.v.rules(),
                        self.v.player(),
                        *domain,
                        rank,
                    )
                };
                Some(formation_bonus(
                    self.best_unit(*domain),
                    *percent,
                    unlocked(MilitaryFormation::Corps),
                    unlocked(MilitaryFormation::Army),
                ))
            })
            .sum()
    }

    fn power(&self, amount: i32, turn: i32) -> i32 {
        let deficit = self.v.free_city_power(self.c.id).unwrap_or(0)
            < i32::from(self.c.required_power(self.v.rules()));
        let current = if deficit {
            self.stream((Q8::ticks_i32(self.production)) / 2, turn)
        } else {
            0
        };
        // ValueManager::PowerValue floors positive power at GPP_SCIENTIST.
        Q8::floor_whole(current.max(self.stream(amount * 128, turn)))
    }

    fn feature_adjacency(&self, role: DistrictRole, feature: Feature, y: Yields, turn: i32) -> i32 {
        let v = self.v;
        let has = |&p: &PlotId| v.remembered_plot(p).is_some_and(|m| m.feature == feature);
        let tiles = || v.city_radius(self.c.id).filter(has);
        if !tiles().any(|p| v.visible_owning_city(p) == Some(self.c.id)) {
            return 0;
        }
        let count = if let Some(d) = self
            .c
            .districts
            .iter()
            .filter_map(|&id| v.own_district(id))
            .find(|d| v.rules().district(d.kind).role == role)
        {
            v.neighbors(d.plot)
                .into_iter()
                .filter(|p| p.is_some())
                .filter(has)
                .count()
        } else {
            tiles().count()
        };
        Q8::floor_whole(self.stream(value::normalize(y) * count as i32, turn))
    }

    fn amenities(&self, amount: i32, turn: i32) -> i32 {
        Q8::floor_whole(
            value::amenity(self.forecast, amount, self.discount, self.horizon)
                - value::amenity(self.forecast, amount, self.discount, turn),
        )
    }

    fn owned_resources(&self, class: c6_rules::ResourceClass) -> i32 {
        // CountLocalResources, unlike the actual diversity grant, includes
        // duplicate and unimproved visible deposits in the working city.
        self.v
            .city_radius(self.c.id)
            .filter(|&p| self.v.visible_owning_city(p) == Some(self.c.id))
            .filter_map(|p| self.v.remembered_plot(p).map(|m| m.resource))
            .filter(|k| k.is_some())
            .filter(|&k| self.v.rules().resource(k).class == class)
            .count() as i32
    }

    pub(super) fn building_effects(&self, b: &BuildingDef, turn: i32) -> i32 {
        use Channel::*;
        use ModifierOp::*;
        let v = self.v;
        let mut pv = self.training(b, turn) + self.formation_value(&b.modifiers);
        if b.grants_trade_route
            && !b
                .trade_route_blocker
                .is_some_and(|k| self.c.has_building(k))
        {
            pv += Q8::floor_whole(self.trade_route(1, turn, self.horizon));
        }
        if let Some((era, percent)) = b.enhanced_tourism {
            let current = v.city_tourism(self.c.id).unwrap_or(0);
            let base = (percent as f32 * 0.01 * current as f32 * 256.0) as i32;
            let multiplier = (1.0 - 0.1 * (era as i32 - v.player().era as i32) as f32).max(1.0);
            pv += Q8::floor_whole(self.stream((base * (multiplier * 256.0) as i32) >> 8, turn));
        }
        for (index, m) in b.modifiers.iter().chain(&b.empire_modifiers).enumerate() {
            // GameRequirementSetAnalyzer omits unregistered tests. Empty ALL
            // succeeds (loyalty, governor promotion, technology, features),
            // empty ANY fails (Palgum fresh water).
            pv += match (m.channel, &m.op, &m.predicate) {
                (YieldFlat, AddYields(y), test) if m.target == TargetKind::Plot => {
                    let subjects = match test {
                        Predicate::FreshWater => 0,
                        Predicate::PassableFeature => {
                            v.city_plot_count(self.c.id, None).unwrap_or(0)
                        }
                        _ => v
                            .city_plot_count(self.c.id, Some((b.kind, index)))
                            .unwrap_or(0),
                    };
                    self.plot_effect(*y, turn) * subjects
                }
                (YieldFlat, AddYields(y), Predicate::CityLoyalty { .. }) => {
                    Q8::floor_whole(self.stream(value::normalize(*y), turn))
                }
                (YieldFlat, AddYields(y), test @ (Predicate::HasTech(_) | Predicate::Any(_))) => {
                    if matches!(test, Predicate::Any(_)) && !v.player().ages.age.is_golden() {
                        continue;
                    }
                    let rate =
                        value::normalize(*y) / if self.c.has_building(b.kind) { 1 } else { 2 };
                    Q8::floor_whole(self.stream(rate, turn))
                }
                (
                    DistrictAdjacencyFlat,
                    PerAdjacentFeature(feature, y),
                    Predicate::DistrictRole(role),
                ) => self.feature_adjacency(*role, *feature, *y, turn),
                (CityPower, Add(amount), _) => self.power(*amount, turn),
                (StockpileCapacity, Add(_), _) => Q8::floor_whole(
                    v.rules()
                        .units
                        .iter()
                        .filter(|u| u.prereq_resource.is_some())
                        .filter_map(|u| self.potential_unit(u.kind))
                        .max()
                        .unwrap_or(0)
                        .max(0),
                ),
                (InfluencePerTurn, Add(points), _) => {
                    Q8::floor_whole(self.stream(128 * points, turn))
                }
                (DiplomaticFavor, Add(favor), _) => Q8::floor_whole(self.stream(179 * favor, turn)),
                (SpyCapacity, Add(n), _) => Q8::floor_whole(self.stream(20 * 256 * n, turn)),
                (SpyOffense, Add(amount), _) => {
                    let spies = v
                        .owned_units()
                        .filter(|(_, u)| v.rules().unit(u.kind).flags.spy)
                        .count() as i32;
                    Q8::floor_whole(value::fixed(
                        (spies * amount * 256 / 20) * 20,
                        self.discount,
                        turn,
                    ))
                }
                (Housing, Add(n), Predicate::HasGovernor) => {
                    let delta = i32::from(*n > 0);
                    self.outputs
                        .iter()
                        .filter(|f| v.player().governor_assignments.contains(&f.city().id))
                        .map(|&forecast| {
                            let h = value::Housing::forecast(v, forecast);
                            Q8::floor_whole(h.interval(delta, self.discount, turn, self.horizon))
                        })
                        .sum()
                }
                (Amenities, ResourceDiversity(class, n), _) => {
                    self.amenities(n * self.owned_resources(*class), turn)
                }
                (Amenities, Add(n), Predicate::OwnedFeatureWithinThree(_)) => {
                    self.amenities(*n, turn)
                }
                (CombatStrength, Add(n), _)
                    if m.target == TargetKind::City
                        && self.c.outer_hp > 0
                        && v.own_city_defense(self.c.id).unwrap_or(0) > 0 =>
                {
                    256 * n
                }
                (TourismPerFeature, Add(n), _) => {
                    let features = v
                        .city_radius(self.c.id)
                        .filter(|&p| {
                            v.remembered_plot(p).is_some_and(|m| {
                                !matches!(m.feature, Feature::None | Feature::Lake)
                                    || v.natural_wonder(p).is_some()
                            })
                        })
                        .count() as i32;
                    Q8::floor_whole(self.stream((features + n) * 256, turn))
                }
                // OwnerCity isn't registered for Lighthouse housing. Domain
                // production reads UnitDomain but the stock row sets Domain.
                // Half-unit population amounts become zero on integer input.
                _ => 0,
            }
        }
        pv
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use c6_core::{PlayerId, UnitId};
    use c6_rules::{Terrain, stock_rules};
    use c6_sim::state::{Board, GameState, Player};
    use c6_sim::{lifecycle, visibility};

    fn fixture(test: impl FnOnce(&Evaluation<'_>)) {
        with_city(|_, _, _| {}, test);
    }
    pub(in crate::npc::production) fn with_city(
        setup: impl FnOnce(&mut c6_sim::WorldMut<'_>, PlayerId, CityId),
        test: impl FnOnce(&Evaluation<'_>),
    ) {
        let r = stock_rules();
        let mut state = GameState::new(
            7,
            7,
            200,
            Board::new(10, 10, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let actor = w.add_player(Player::new(
            PlayerId::NONE,
            "Minor".into(),
            PlayerKind::CityState,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
        let center = PlotId::new(55);
        let city = lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, center, "Minor".into());
        let [a, b, c, d, e, f] = w.state().board().geometry().neighbors_raw(center);
        for x in [a, b] {
            w.set_resource(x, c6_core::ResourceKind::Wheat);
        }
        for x in [c, d, e] {
            w.set_terrain(x, Terrain::Coast, false);
        }
        w.set_feature(e, Feature::Ice);
        w.set_resource(d, c6_core::ResourceKind::Fish);
        w.set_improvement(d, c6_core::ImprovementKind::FishingBoats);
        w.set_feature(f, Feature::Marsh);
        w.set_resource(PlotId::new(57), c6_core::ResourceKind::Wheat);
        w.edit_city(city, |c| c.worked_plots.clear());
        setup(&mut w, actor, city);
        visibility::refresh_all(&mut w);
        let sim = c6_sim::Simulator::from_snapshot(state.clone());
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let c = v.own_city(city).unwrap();
        let mut prior = c6_core::BitMask128::default();
        for k in [c6_core::UnitKind::Archer, c6_core::UnitKind::Horseman] {
            prior.insert(r.unit(k).prereq_tech.unwrap().index());
        }
        let m = Military::assess(&v, c, &[], prior);
        let (research, outputs) = Research::forecasts(&v);
        assert_eq!(outputs[0].yields(), v.city_yields(city));
        assert_eq!(Some(outputs[0].net_amenities()), v.city_net_amenities(city));
        let eval = Evaluation::new(&v, outputs[0], &outputs, research, m, 256);
        test(&eval);
    }

    #[test]
    fn plot_effects_use_assigned_passable_subjects_and_truncate_individually() {
        fixture(|eval| {
            let r = eval.v.rules();
            let building = |key: &str| r.available_buildings().find(|b| b.key == key).unwrap();
            let turn = (1..30).find(|&t| eval.stream(256, t) % 512 >= 256).unwrap();
            let per = Q8::floor_whole(eval.stream(256, turn) / 2);
            let water = building("water_mill");
            assert_eq!(eval.v.city_plot_count(eval.c.id, None), Some(6));
            assert_eq!(eval.building_effects(water, turn), 2 * per);
            let base = value::normalize(eval.v.building_output(eval.c.id, water.kind).unwrap())
                + 256 * eval.v.player().era as i32;
            let projected = eval.stream(base, turn) + 2 * per;
            assert_eq!(eval.building_at(water.kind, turn, false), projected);
            assert_eq!(eval.building_at(water.kind, turn, true), 2 * projected);
            assert_ne!(2 * per, Q8::floor_whole(eval.stream(256, turn)));
            assert_eq!(eval.building_effects(building("zoo"), turn), per);
            let lighthouse = building("lighthouse");
            let capacity = Q8::floor_whole(eval.trade_route(1, turn, eval.horizon));
            assert!(capacity > 0);
            let no_quotes = Evaluation::new(
                eval.v,
                eval.forecast,
                eval.outputs,
                eval.research,
                eval.military.clone(),
                0,
            );
            assert_eq!(
                no_quotes.building_effects(lighthouse, turn) + capacity,
                eval.building_effects(lighthouse, turn)
            );
            assert_eq!(eval.v.city_tourism(CityId::NONE), None);
            assert_eq!(
                eval.building_effects(lighthouse, turn),
                eval.training(lighthouse, turn) + capacity + 2 * per
            );
            let shipyard = building("shipyard");
            assert_eq!(
                eval.building_effects(shipyard, turn) - eval.training(shipyard, turn),
                per
            );
            assert_eq!(eval.building_effects(building("palgum"), turn), 0);
            assert_eq!(eval.v.city_plot_count(CityId::NONE, None), None);
            assert_eq!(
                eval.v
                    .city_plot_count(eval.c.id, Some((water.kind, usize::MAX))),
                None
            );
        });
    }
    #[test]
    fn training_uses_production_without_units_and_power_effects_are_separate() {
        fixture(|eval| {
            let find = |key: &str| {
                eval.v
                    .rules()
                    .available_buildings()
                    .find(|b| b.key == key)
                    .unwrap()
            };
            let turn = 3;
            assert_eq!(eval.v.owned_units().count(), 0);
            let prod = Q8::ticks_i32(eval.production);
            assert!(prod > 0);
            for (key, divisor) in [("barracks", 8), ("airport", 4)] {
                assert_eq!(
                    eval.training(find(key), turn),
                    Q8::floor_whole(eval.stream(prod / divisor, turn))
                );
            }
            assert_eq!(
                eval.building_effects(find("hydroelectric_dam"), turn),
                Q8::floor_whole(eval.stream(3 * 256, turn))
                    + Q8::floor_whole(eval.stream(256, turn))
            );
            assert_eq!(
                eval.building_effects(find("monument"), turn),
                Q8::floor_whole(eval.stream(256, turn))
            );
        });
    }

    #[test]
    fn locked_unit_forecast_includes_research_and_strict_horizon_without_authorizing_orders() {
        fixture(|eval| {
            let research = crate::npc::development::Research::new(eval.v);
            let k = c6_core::UnitKind::Archer;
            let tech = eval.v.rules().unit(k).prereq_tech.unwrap();
            let turns = research.tech(eval.v, tech);
            assert!(turns > 0);
            let item = ProductionItem::Unit(k);
            let finish = 5 + turns + eval.v.production_turns(eval.c.id, item).unwrap();
            assert_eq!(eval.v.production_cost(eval.c.id, item), None);
            assert!(eval.v.potential_combat_unit(eval.c.id, k));
            assert!(!eval.v.potential_combat_unit(CityId::NONE, k));
            assert!(
                !eval
                    .v
                    .potential_combat_unit(eval.c.id, c6_core::UnitKind::Builder)
            );
            let mut projected = Evaluation::new(
                eval.v,
                eval.forecast,
                eval.outputs,
                eval.research,
                eval.military.clone(),
                0,
            );
            projected.horizon = finish;
            assert_eq!(projected.potential_unit(k), None);
            projected.horizon += 1;
            let income = projected
                .military
                .unit_income(eval.v, eval.c, eval.v.rules().unit(k))
                .unwrap();
            assert_eq!(
                projected.potential_unit(k),
                Some(projected.stream(income, finish))
            );
            assert_eq!(projected.unit(k), None);
        });
    }

    #[test]
    fn barracks_values_future_horsemen_only_with_a_local_supply() {
        for supply in [false, true] {
            with_city(
                |w, actor, city| {
                    w.edit_player_facts(actor, |facts| {
                        facts
                            .techs
                            .insert(c6_core::TechKind::AnimalHusbandry.index())
                    });
                    w.edit_city(city, |c| c.population = 12);
                    if supply {
                        let center = w.state().cities().get(city).unwrap().plot;
                        let p = w.state().board().geometry().neighbors_raw(center)[0];
                        w.set_resource(p, c6_core::ResourceKind::Horses);
                    }
                },
                |eval| {
                    assert_eq!(eval.unit(c6_core::UnitKind::Horseman), None);
                    let horse = eval.potential_unit(c6_core::UnitKind::Horseman).unwrap();
                    assert_eq!(horse > 0, supply);
                    let b = eval.v.rules().building(c6_core::BuildingKind::Barracks);
                    let bonus = eval.building_effects(b, 2) - eval.training(b, 2);
                    assert_eq!(bonus, Q8::floor_whole(horse));
                    assert_eq!(bonus > 0, supply);
                },
            );
        }
    }

    #[test]
    fn research_efficiency_uses_prior_proposals_and_not_the_live_tech_frontier() {
        fixture(|eval| {
            let v = eval.v;
            let score = |k| eval.military.efficiencies(v, v.rules().unit(k)).1;
            assert_eq!(score(c6_core::UnitKind::Warrior), 256);
            let first = Military::assess(v, eval.c, &[], Default::default());
            assert_eq!(
                first
                    .efficiencies(v, v.rules().unit(c6_core::UnitKind::Archer))
                    .1,
                0
            );
            assert_eq!(score(c6_core::UnitKind::Archer), 256);
            assert_eq!(score(c6_core::UnitKind::Bomber), 0);
            let ship = v
                .rules()
                .units
                .iter()
                .find(|d| {
                    d.domain == Domain::Sea
                        && d.is_combat()
                        && d.trainable()
                        && d.prereq_civic.is_some()
                        && !d.flags.unique
                })
                .unwrap();
            assert_eq!(score(ship.kind), 0);
        });
    }

    #[test]
    fn only_the_explorer_pseudo_yield_omits_recon_from_combat_samples() {
        fixture(|eval| {
            let v = eval.v;
            let later = v.rules().unit(c6_core::UnitKind::Scout).upgrade_to.unwrap();
            let sample = |kind| Sighting {
                damage: 0,
                formation: Default::default(),
                age: 1,
                owner: v.actor(),
                side: PlayerKind::CityState,
                unit: UnitId::new(0),
                kind,
                plot: eval.c.plot,
            };
            let report = |units: &[Sighting]| {
                Military::assess(v, eval.c, units, Default::default())
                    .efficiencies(v, v.rules().unit(c6_core::UnitKind::Warrior))
                    .1
            };
            assert_eq!(report(&[sample(c6_core::UnitKind::Scout)]), 256);
            let expected = 65536
                / c6_sim::combat::neutral_efficiency(
                    v.rules().unit(later),
                    v.rules().unit(c6_core::UnitKind::Warrior),
                );
            assert_ne!(expected, 256);
            assert_eq!(
                report(&[sample(c6_core::UnitKind::Scout), sample(later)]),
                expected as i32
            );
        });
    }

    #[test]
    fn obsolete_premium_requires_a_live_copy_and_leaves_raw_upgrade_efficiency_alone() {
        let rules = stock_rules();
        for retained in [false, true] {
            with_city(
                |w, actor, city| {
                    if retained {
                        c6_sim::economy::complete_item(
                            w,
                            city,
                            ProductionItem::Unit(c6_core::UnitKind::Warrior),
                        );
                    }
                    w.edit_player_facts(actor, |facts| {
                        facts.techs.insert(c6_core::TechKind::Gunpowder.index())
                    });
                },
                |eval| {
                    let d = rules.unit(c6_core::UnitKind::Warrior);
                    let v = eval.v;
                    let raw = eval.military.efficiencies(v, d).1;
                    assert_eq!(raw, if retained { 256 } else { 0 });
                    let expected = (raw * 3
                        + 128 * i32::from(d.melee > v.player().highest_melee_strength))
                        * eval.military.preference.max(0)
                        >> 8;
                    assert_eq!(eval.military.unit_income(v, eval.c, d), Some(expected));
                    assert!(eval.unit(c6_core::UnitKind::Warrior).is_none());
                },
            );
        }
    }

    #[test]
    fn inland_forecast_rejects_ships_but_air_without_a_base_gets_only_normal_income() {
        with_city(
            |w, actor, city| {
                let center = w.state().cities().get(city).unwrap().plot;
                for p in w.state().board().geometry().neighbors_raw(center) {
                    w.set_terrain(p, Terrain::Grassland, false);
                }
                w.edit_player(actor, |player| {
                    player.strategic_stock[c6_core::ResourceKind::Aluminum.index()] = 20
                });
            },
            |eval| {
                let v = eval.v;
                let c = eval.c;
                assert!(!v.potential_combat_unit(c.id, c6_core::UnitKind::Galley));
                assert!(v.potential_combat_unit(c.id, c6_core::UnitKind::Bomber));
                assert_eq!(v.aerodrome_capacity(c.id), None);
                assert_eq!(
                    v.production_cost(c.id, ProductionItem::Unit(c6_core::UnitKind::Bomber)),
                    None
                );
                let d = v.rules().unit(c6_core::UnitKind::Bomber);
                let expected = (eval.military.efficiencies(v, d).1
                    + 128 * i32::from(d.melee > v.player().highest_melee_strength)
                    + 512 * i32::from(d.flags.wmd_capable))
                    * 3;
                assert_eq!(eval.military.unit_income(v, c, d), Some(expected));
                for u in v
                    .rules()
                    .units
                    .iter()
                    .filter(|u| u.flags.unique || u.flags.major_civ_only)
                {
                    assert!(!v.potential_combat_unit(c.id, u.kind));
                }
            },
        );
    }

    #[test]
    fn district_contract_uses_the_higher_of_current_and_retained_scores() {
        with_city(
            |w, actor, city| {
                w.edit_player_facts(actor, |facts| {
                    facts.techs.insert(c6_core::TechKind::Writing.index())
                });
                let center = w.state().cities().get(city).unwrap().plot;
                let p = w.state().board().geometry().neighbors_raw(center)[0];
                w.set_resource(p, c6_core::ResourceKind::NONE);
            },
            |eval| {
                let v = eval.v;
                let city = eval.c.id;
                let kind = c6_core::DistrictKind::Campus;
                let mut contracts = Contracts::default();
                let plot = v
                    .city_radius(city)
                    .find(|&plot| {
                        v.production_cost(city, ProductionItem::District { kind, plot })
                            .is_some()
                    })
                    .unwrap();
                let item = ProductionItem::District { kind, plot };
                let buildings = BuildingBids::new(eval);
                let current = eval
                    .district(
                        kind,
                        plot,
                        item,
                        DistrictScoring::new(eval.forecast, v, &buildings),
                    )
                    .unwrap();
                contracts.districts.push(DistrictGoal {
                    city,
                    kind,
                    plot,
                    value: current - 1,
                    reservation: crate::npc::production::Reservation::Held,
                    stage: Stage::Build,
                    waited: 0,
                });
                assert_eq!(
                    contracts.district_request(v, city, eval, &buildings),
                    Some((current, item))
                );
                assert_eq!(contracts.districts[0].value, current);
                contracts.districts[0].value += 1;
                let mut restored: Contracts =
                    bincode::deserialize(&bincode::serialize(&contracts).unwrap()).unwrap();
                assert_eq!(
                    restored.district_request(v, city, eval, &buildings),
                    Some((current + 1, item))
                );
                assert_eq!(restored, contracts);
            },
        );
    }

    #[test]
    fn formation_rewards_per_unlocked_rank_and_halves_before_unlock() {
        let pv = 15 * 256;
        assert_eq!(formation_bonus(pv, 25, false, false), 256);
        assert_eq!(formation_bonus(pv, 25, true, false), 3 * 256);
        assert_eq!(formation_bonus(pv, 25, true, true), 6 * 256);
    }
}
