//! XP2 GameEffectAnalyzer evaluates the prospective modifier separately from
//! base yields. Each subject contributes an integer ExpectedBonusValue before
//! the next subject is visited, including unworked tiles.
use super::*;
use c6_core::Yields;
use c6_rules::{
    BuildingDef, Channel, Domain, Feature, ModifierDef, ModifierOp, Predicate, TargetKind,
    training::TrainingFlags,
};

fn whole(q: i32) -> i32 {
    (q >> 8) << 8
}

fn formation_bonus(unit: i32, percentage: i32, corps: bool, army: bool) -> i32 {
    let amount = ((i64::from(unit) * i64::from(percentage * 256 / 100)) >> 8) as i32;
    if !army && !corps {
        whole(amount / 2)
    } else {
        whole(amount) * (i32::from(corps) + i32::from(army))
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
            .map(|(i, x)| whole(self.stream(x * 256 / 100, turn) >> if i == 5 { 2 } else { 1 }))
            .sum()
    }

    fn training(&self, building: &BuildingDef, turn: i32) -> i32 {
        // CityTrainedUnits visits the city once, even for an empty army.
        // AdjustUnitXp normalizes the XP percentage as gold, then scales
        // that rate by city production, with no specific trained unit.
        let Some(t) = building.training else { return 0 };
        let mut flags = TrainingFlags::default();
        flags.insert(t);
        let rate = (flags.xp_bonus() * 256 / 100) / 2;
        let base = self.production * 256 / 100;
        whole(self.stream((base * rate) >> 8, turn))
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
            .max_by_key(|u| {
                (
                    self.military.efficiencies(self.v, u),
                    std::cmp::Reverse(u.collection_index),
                )
            })
            .and_then(|u| self.unit(u.kind))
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
            self.stream((self.production * 256 / 100) / 2, turn)
        } else {
            0
        };
        // ValueManager::PowerValue floors positive power at GPP_SCIENTIST.
        whole(current.max(self.stream(amount * 128, turn)))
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
        whole(self.stream(value::normalize(y) * count as i32, turn))
    }

    fn amenities(&self, amount: i32, turn: i32) -> i32 {
        whole(
            value::amenity(self.v, self.c.id, amount, self.discount, self.horizon)
                - value::amenity(self.v, self.c.id, amount, self.discount, turn),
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
            pv += whole(self.trade_route(1, turn, self.horizon));
        }
        if let Some((era, percent)) = b.enhanced_tourism {
            let current = v.city_tourism(self.c.id).unwrap_or(0);
            let base = (percent as f32 * 0.01 * current as f32 * 256.0) as i32;
            let multiplier = (1.0 - 0.1 * (era as i32 - v.player().era as i32) as f32).max(1.0);
            pv += whole(self.stream((base * (multiplier * 256.0) as i32) >> 8, turn));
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
                    whole(self.stream(value::normalize(*y), turn))
                }
                (YieldFlat, AddYields(y), test @ (Predicate::HasTech(_) | Predicate::Any(_))) => {
                    if matches!(test, Predicate::Any(_)) && !v.player().ages.age.is_golden() {
                        continue;
                    }
                    let rate =
                        value::normalize(*y) / if self.c.has_building(b.kind) { 1 } else { 2 };
                    whole(self.stream(rate, turn))
                }
                (
                    DistrictAdjacencyFlat,
                    PerAdjacentFeature(feature, y),
                    Predicate::DistrictRole(role),
                ) => self.feature_adjacency(*role, *feature, *y, turn),
                (CityPower, Add(amount), _) => self.power(*amount, turn),
                (StockpileCapacity, Add(_), _) => whole(
                    v.rules()
                        .units
                        .iter()
                        .filter(|u| u.prereq_resource.is_some())
                        .filter_map(|u| self.unit(u.kind))
                        .max()
                        .unwrap_or(0)
                        .max(0),
                ),
                (InfluencePerTurn, Add(points), _) => whole(self.stream(128 * points, turn)),
                (DiplomaticFavor, Add(favor), _) => whole(self.stream(179 * favor, turn)),
                (SpyCapacity, Add(n), _) => whole(self.stream(20 * 256 * n, turn)),
                (SpyOffense, Add(amount), _) => {
                    let spies = v
                        .owned_units()
                        .filter(|(_, u)| v.rules().unit(u.kind).flags.spy)
                        .count() as i32;
                    whole(value::fixed(
                        (spies * amount * 256 / 20) * 20,
                        self.discount,
                        turn,
                    ))
                }
                (Housing, Add(n), Predicate::HasGovernor) => {
                    let delta = i32::from(*n > 0);
                    v.owned_cities()
                        .filter(|(id, _)| v.player().governor_assignments.contains(id))
                        .map(|(id, _)| {
                            whole(
                                value::housing(v, id, delta, self.discount, self.horizon)
                                    - value::housing(v, id, delta, self.discount, turn),
                            )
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
                    whole(self.stream((features + n) * 256, turn))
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
mod tests {
    use super::*;
    use c6_core::{PlayerId, UnitId};
    use c6_rules::{Terrain, stock_rules};
    use c6_sim::{SimRuntime, lifecycle, visibility};
    use c6_state::{Board, DeltaLog, GameState, Player};

    fn fixture(test: impl FnOnce(&Evaluation<'_>)) {
        let (r, ids) = stock_rules();
        let mut state = GameState::new(
            7,
            7,
            200,
            Board::new(10, 10, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let actor = w.add_player(Player::new(
            PlayerId::NONE,
            "Minor".into(),
            PlayerKind::CityState,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ));
        let center = PlotId::new(55);
        let city = lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            actor,
            UnitId::NONE,
            center,
            "Minor".into(),
        );
        let [a, b, c, d, e, f] = w.state().board().geometry().neighbors_raw(center);
        for x in [a, b] {
            w.set_resource(x, ids.wheat);
        }
        for x in [c, d, e] {
            w.set_terrain(x, Terrain::Coast, false);
        }
        w.set_feature(e, Feature::Ice);
        w.set_resource(d, ids.fish);
        w.set_improvement(d, ids.fishing_boats);
        w.set_feature(f, Feature::Marsh);
        w.set_resource(PlotId::new(57), ids.wheat);
        w.edit_city(city, |c| c.worked_plots.clear());
        let mut rt = SimRuntime::rebuild(w.state());
        visibility::refresh_all(r, &mut w, &mut rt);
        let v = PlayerView::new(r, ids, &state, &rt, actor).unwrap();
        let m = Military::default();
        let c = v.own_city(city).unwrap();
        let eval = Evaluation::new(&v, c, &m, 256);
        test(&eval);
    }

    #[test]
    fn plot_effects_use_assigned_passable_subjects_and_truncate_individually() {
        fixture(|eval| {
            let r = eval.v.rules();
            let building = |key: &str| r.buildings.iter().find(|b| b.key == key).unwrap();
            let turn = (1..30).find(|&t| eval.stream(256, t) % 512 >= 256).unwrap();
            let per = whole(eval.stream(256, turn) / 2);
            let water = building("water_mill");
            assert_eq!(eval.v.city_plot_count(eval.c.id, None), Some(6));
            assert_eq!(eval.building_effects(water, turn), 2 * per);
            let base = value::normalize(eval.v.building_output(eval.c.id, water.kind).unwrap())
                + 256 * eval.v.player().era as i32;
            let projected = eval.stream(base, turn) + 2 * per;
            assert_eq!(eval.building_at(water.kind, turn, false), projected);
            assert_eq!(eval.building_at(water.kind, turn, true), 2 * projected);
            assert_ne!(2 * per, whole(eval.stream(256, turn)));
            assert_eq!(eval.building_effects(building("zoo"), turn), per);
            let lighthouse = building("lighthouse");
            let capacity = whole(eval.trade_route(1, turn, eval.horizon));
            assert!(capacity > 0);
            let no_quotes = Evaluation::new(eval.v, eval.c, eval.military, 0);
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
                    .buildings
                    .iter()
                    .find(|b| b.key == key)
                    .unwrap()
            };
            let turn = 3;
            assert_eq!(eval.v.owned_units().count(), 0);
            let prod = eval.production * 256 / 100;
            assert!(prod > 0);
            for (key, divisor) in [("barracks", 8), ("airport", 4)] {
                assert_eq!(
                    eval.training(find(key), turn),
                    whole(eval.stream(prod / divisor, turn))
                );
            }
            assert_eq!(
                eval.building_effects(find("hydroelectric_dam"), turn),
                whole(eval.stream(3 * 256, turn)) + whole(eval.stream(256, turn))
            );
            assert_eq!(
                eval.building_effects(find("monument"), turn),
                whole(eval.stream(256, turn))
            );
        });
    }

    #[test]
    fn formation_rewards_per_unlocked_rank_and_halves_before_unlock() {
        let pv = 15 * 256;
        assert_eq!(formation_bonus(pv, 25, false, false), 256);
        assert_eq!(formation_bonus(pv, 25, true, false), 3 * 256);
        assert_eq!(formation_bonus(pv, 25, true, true), 6 * 256);
    }
}
