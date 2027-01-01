use super::*;
impl Evaluation<'_> {
    #[inline]
    pub fn matches(&self, pred: &Predicate) -> bool {
        matches!(pred, Predicate::Always) || self.evaluate(pred).unwrap_or(false)
    }

    // The compiler supplies constant leaf predicates. Keep the small field
    // tests inline and share the contextual tests with ordinary previews.
    #[inline(always)]
    pub(super) fn fact(&self, pred: &Predicate) -> Option<bool> {
        use Predicate::*;
        let Self {
            state,
            player,
            city,
            unit,
            plot,
            ..
        } = *self;
        let rules = state.rules();
        let b = state.board();
        let owner = self.owner();
        let combat = self.combat.as_ref();
        let kind = self.target.or_else(|| unit.map(|u| u.kind));
        let definition = || kind.map(|k| state.rules().unit(k));
        Some(match pred {
            CityStatePlayer => player?.kind == PlayerKind::CityState,
            PlayerEraAtLeast(era) => player?.era >= *era,
            Age(age) => player?.ages.age == *age,
            HasCapital => player?.capital.is_some(),
            AtWar => !state.diplomacy().war_mask(owner).is_empty(),
            HasTech(tech) => player?.has_tech(*tech),
            HasCivic(civic) => player?.has_civic(*civic),
            CityOnCoast => b.is_coastal_land(city?.plot),
            PopulationAtLeast(n) => city?.population >= *n,
            CityPowered => crate::economy::power::fully_powered(state, city?),
            CityLoyalty { min, max } => (*min..=*max).contains(&city?.loyalty),
            HasExactBuilding(kind) => city?.has_operating_building(*kind),
            HasBuilding(kind) => city?.has_operating_building(state.mapped_building(owner, *kind)),
            EcstaticCity => crate::economy::city_net_amenities(state, city?.id) >= 5,
            HappyCity => crate::economy::city_net_amenities(state, city?.id) >= 3,
            AdjacencyAtLeast(n) => self.adjacency >= *n,
            IsCapital => player?.capital == city?.id,
            AdjacentTerrain(t) => state.adjacent_terrain(plot?, *t),
            Terrain(t) => b.terrain(plot?) == *t,
            Feature(f) => b.feature(plot?) == *f,
            Hills => b.is_hills(plot?),
            ReligiousUnit => unit.is_some_and(|u| rules.unit(u.kind).religious_strength > 0),
            UnitType(k) => kind == Some(*k),
            Builder => definition()?.flags.can_improve,
            Settler => definition()?.flags.can_found_city,
            CombatUnit => definition()?.is_combat(),
            UnitDomain(domain) => definition()?.domain == *domain,
            AbilityTags(tags) => definition()?.flags.ability_tags.matches(*tags),
            CavalryAbilityClass => definition()?.cavalry_ability_class(),
            UnitClass(class) => definition()?.class == *class,
            PromotionClass(class) => definition()?.promotion_class == *class,
            SpreadsReligion => unit.is_some_and(|u| rules.unit(u.kind).flags.can_spread_religion),
            CombatAttacking => combat?.attacking,
            CombatDefending => !combat?.attacking,
            CombatMethod(m) => combat?.method == Some(*m),
            CombatVsAntiAir => combat?.opponent?.flags.anti_air_class,
            CombatVsUnitClass(cls) => combat?.opponent?.promotion_class == *cls,
            _ => return self.evaluate(pred),
        })
    }

    fn evaluate(&self, pred: &Predicate) -> Option<bool> {
        let Self {
            state,
            player,
            city,
            unit,
            ..
        } = *self;
        let rules = state.rules();

        use crate::state::ProductionItem as Item;
        use Predicate::*;
        let b = state.board();
        let owner = self.owner();
        let kind = self.target.or_else(|| unit.map(|u| u.kind));
        let plot = self.plot;
        let combat = self.combat.as_ref();
        let at_war = || {
            plot.and_then(|p| b.owner(p))
                .is_some_and(|id| state.is_at_war(owner, id))
        };
        let definition = || kind.map(|k| rules.unit(k));

        let production = || self.production_item();
        // A remembered quote supplies a partner without a live destination plot.
        let partner = || plot.map_or(self.foreign_player.map(|p| p.id), |p| b.owner(p));
        let foreign = || partner().filter(|&p| p != owner);
        let recent = |turn, duration| crate::modifiers::recent(state.turn(), turn, duration);
        let operating = |c| completed_districts(state, c).filter(|d| !d.pillaged);
        let is_kind =
            |actual, kind| actual == kind || rules.district(actual).replaces == Some(kind);
        let neighbors = |plot| {
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        let active_district = |p| {
            b.district(p)
                .and_then(|id| state.districts().get(id))
                .filter(|d| d.completed && !d.pillaged)
        };
        let adjacent_district = |p, kind| {
            b.retained_adjacency
                .iter()
                .find(|&&(q, k, _)| q == p && k == kind)
                .map(|x| x.2)
                .unwrap_or_else(|| {
                    neighbors(p)
                        .filter_map(active_district)
                        .any(|d| d.kind == kind || rules.district(d.kind).replaces == Some(kind))
                })
        };
        Some(match pred {
            CityStatePlayer
            | PlayerEraAtLeast(..)
            | Age(..)
            | HasCapital
            | AtWar
            | HasTech(..)
            | HasCivic(..)
            | CityOnCoast
            | PopulationAtLeast(..)
            | CityPowered
            | CityLoyalty { .. }
            | HasExactBuilding(..)
            | HasBuilding(..)
            | EcstaticCity
            | HappyCity
            | AdjacencyAtLeast(..)
            | IsCapital
            | AdjacentTerrain(..)
            | Terrain(..)
            | Feature(..)
            | Hills
            | ReligiousUnit
            | UnitType(..)
            | Builder
            | Settler
            | CombatUnit
            | UnitDomain(..)
            | AbilityTags(..)
            | CavalryAbilityClass
            | UnitClass(..)
            | PromotionClass(..)
            | SpreadsReligion
            | CombatAttacking
            | CombatDefending
            | CombatMethod(..)
            | CombatVsAntiAir
            | CombatVsUnitClass(..) => return self.fact(pred),
            // Composition
            Always => true,
            Not(p) => !self.matches(p),
            All(list) => list.iter().all(|p| self.matches(p)),
            Any(list) => list.iter().any(|p| self.matches(p)),

            // Players
            Retired(k) if k.applies_to_city() => {
                city.is_some_and(|c| c.owner == owner && c.city_legacies.contains(*k as usize))
            }
            Retired(k) => player?.gp_bonuses.contains(*k as usize),
            MajorHandicap { human, min, max } => player.is_some_and(|p| {
                p.kind == PlayerKind::Major
                    && p.human_difficulty.is_some() == *human
                    && p.difficulty()
                        .is_some_and(|d| (*min as u8..=*max as u8).contains(&(d as u8)))
            }),
            CityStateOfCategory(category) => player.is_some_and(|p| {
                p.kind == PlayerKind::CityState
                    && p.city_state.is_some_and(|k| k.category() == *category)
            }),
            // Player::Stats counts surviving combat units. Formation size and
            // noncombat support units don't contribute extra entries.
            CombatUnitsAtLeast(n) => player.is_some_and(|p| {
                let count = usize::from(*n);
                p.units
                    .iter()
                    .filter_map(|&id| state.units().get(id))
                    .filter(|u| u.hp > 0 && rules.unit(u.kind).is_combat())
                    .take(count)
                    .count()
                    == count
            }),
            // Vilnius checks patronage and alliance level directly. Congress
            // suspension and peace are absent from its three requirements.
            ReceivesCityStateBonus(c6_rules::CityState::Vilnius) => {
                state.players().iter().any(|(id, minor)| {
                    minor.alive
                        && minor.city_state == Some(c6_rules::CityState::Vilnius)
                        && state.suzerain(id).is_some_and(|patron| {
                            patron == owner
                                || state.ally_at_level(owner, c6_rules::Alliance::Economic, 3)
                                    == Some(patron)
                        })
                })
            }
            ReceivesCityStateBonus(c6_rules::CityState::Auckland)
                if plot.is_some_and(|p| state.board().inland_auckland.contains(&(owner, p))) =>
            {
                false
            }
            ReceivesCityStateBonus(c6_rules::CityState::NanMadol)
                if plot.is_some_and(|p| state.board().inland_districts.contains(&(owner, p))) =>
            {
                false
            }
            ReceivesCityStateBonus(kind) => state.has_city_state_bonus(owner, *kind),
            AtPeaceWithAllMajors => !state.players().iter().any(|(id, p)| {
                p.alive
                    && p.kind == crate::state::PlayerKind::Major
                    && id != owner
                    && state.is_at_war(owner, id)
            }),
            HomeContinent => player
                .and_then(|p| p.home_continent)
                .zip(
                    combat
                        .map(|f| f.defender_plot)
                        .or(plot)
                        .or_else(|| city.map(|c| c.plot)),
                )
                .is_some_and(|(home, p)| state.board().continent(p) == home),
            DifferentReligion => {
                let religion = |p: &crate::state::Player| {
                    p.religion
                        .or_else(|| crate::progression::culture::majority_religion(state, p))
                };
                religion(self.foreign_player?)? != religion(player?)?
            }
            GpClass(k) => self.great_person == Some(*k),
            MilitaryAdvisory(support) => state.congress().resolutions.iter().any(|r| {
                r.support == *support
                    && matches!(r.target,crate::state::congress::Target::Units(class)
                if definition().is_some_and(|def| def.promotion_class == class))
            }),
            Patronage(support) => crate::diplomacy::congress::major_effects(state, owner)
                .is_some_and(|c| {
                    c.resolutions.iter().any(|r| {
                        r.support == *support
                            && matches!(r.target,crate::state::congress::Target::GreatPeople(class)
                if self.great_person == Some(class))
                    })
                }),
            MilitaryAllianceProduction => self.target.is_some_and(|kind| {
                rules.unit(kind).formation != c6_rules::FormationClass::Civilian
                    && state
                        .ally_at_level(owner, c6_rules::Alliance::Military, 2)
                        .is_some_and(|ally| {
                            state.players().iter().any(|(other, p)| {
                                p.alive
                                    && p.kind == crate::state::PlayerKind::Major
                                    && (state.is_at_war(owner, other)
                                        || state.is_at_war(ally, other))
                            })
                        })
            }),
            SharedResearch => state
                .ally_at_level(owner, c6_rules::Alliance::Research, 3)
                .and_then(|id| state.players().get(id))
                .zip(player)
                .is_some_and(|(ally, p)| {
                    p.current_tech == ally.current_tech
                        || p.current_tech.is_some_and(|tech| ally.has_tech(tech))
                        || ally.current_tech.is_some_and(|tech| p.has_tech(tech))
                }),
            CommonMilitaryEnemy => {
                let enemy = self.foreign_player?;
                matches!(enemy.kind, PlayerKind::Major | PlayerKind::CityState)
                    && state.is_at_war(owner, enemy.id)
                    && state.living_allies(owner).any(|(other, kind)| {
                        state.is_at_war(other, enemy.id)
                            && (kind == c6_rules::Alliance::Military
                                || [owner, other].into_iter().any(|id| {
                                    state.players().get(id).and_then(|p| p.leader)
                                        == Some(c6_rules::Leader::Gilgamesh)
                                }))
                    })
            }
            RecentCityCapture(duration) => recent(player?.city_captured_turn, *duration),
            RecentLiberationWar => recent(player?.liberation_war_turn, 10),
            RecentTerritorialWar => recent(player?.territorial_war_turn, 10),
            RecentSurpriseWar => recent(player?.surprise_war_turn, 10),
            RecentWarReceived => recent(player?.war_received_turn, 10),
            RecentCityLiberation => recent(player?.city_liberated_turn, 10),
            GoldenDedication(d) => player.is_some_and(|p| {
                p.ages.age.is_golden() && p.ages.dedications.contains(*d as usize)
            }),
            // PlayerIsSuzerainOfX checks the actual envoy leader, independently
            // of economic alliance sharing for a minor's regular bonus.
            SuzerainOf(city) => state.players().iter().any(|(id, p)| {
                p.alive
                    && p.kind == crate::state::PlayerKind::CityState
                    && p.city_state == Some(*city)
                    && state.suzerain(id) == Some(owner)
            }),

            // Cities
            CityIndustry(effect) => resources::industry(*self, *effect, false),
            CityCorporation(effect) => resources::industry(*self, Some(*effect), true),
            // HasGovernmentTierBuilding checks possession, not operability.
            HasGovernmentBuildingTier(tier) => city?
                .buildings
                .iter_ones()
                .any(|i| rules.buildings[i].government_tier == *tier),
            CityProduct(product) => {
                let c = city?;
                c.owner == owner
                    && c.works.iter().any(
                        |w| matches!(w.kind, c6_rules::WorkKind::Product(k, _) if k == *product),
                    )
            }
            OwnedFeatureWithinThree(feature) => {
                let c = city?;
                state
                    .city_plots(c.id)
                    .any(|p| b.owner(p) == Some(c.owner) && b.feature(p) == *feature)
            }
            DistrictNearShallowWater(kind) => operating(city?).any(|d| {
                is_kind(d.kind, *kind) && state.adjacent_terrain(d.plot, c6_rules::Terrain::Coast)
            }),
            FounderWorshipBuilding => {
                let c = city?;
                c.majority_religion()
                    .and_then(|id| state.religions().get(id))
                    .filter(|r| r.founder == c.owner)
                    .and_then(|r| r.worship)
                    .and_then(|id| rules.belief(id).worship_building)
                    .is_some_and(|b| c.has_building(b))
            }
            HasWorshipBuilding => {
                let c = city?;
                c.buildings
                    .iter_ones()
                    .any(|i| rules.buildings[i].worship && !c.pillaged_buildings.contains(i))
            }
            FoundedByAnotherPlayer => {
                let c = city?;
                c.original_owner != c.owner
            }
            FoundedCoastalHomeContinent => {
                let c = city?;
                c.owner == c.original_owner
                    && b.is_coastal_land(c.plot)
                    && state.players().get(c.owner).is_some_and(|p| {
                        p.home_continent.or_else(|| {
                            state
                                .cities()
                                .get(p.original_capital)
                                .map(|home| b.continent(home.plot))
                        }) == Some(b.continent(c.plot))
                    })
            }
            ForeignContinentCity => {
                let c = city?;
                state.players().get(c.owner).is_some_and(|p| {
                    state.cities().get(p.capital).is_some()
                        && p.home_continent
                            .is_some_and(|home| home != b.continent(c.plot))
                })
            }
            SpecialtyDistricts(n) => {
                operating(city?)
                    .filter(|d| rules.district(d.kind).specialty)
                    .take(*n as usize)
                    .count()
                    == *n as usize
            }
            HasGarrison => {
                let c = city?;
                state
                    .players()
                    .get(c.owner)?
                    .retained_garrisons
                    .contains(&c.id)
                    || crate::economy::center_arrival(state, c).is_some()
                    || crate::economy::garrisons(state, c).next().is_some()
            }
            // City Patron Goddess sets MustBeFunctioning=false on its inverse
            // requirement. Pillaging the first district cannot restore the bonus.
            NoSpecialtyDistrict => {
                !completed_districts(state, city?).any(|d| rules.district(d.kind).specialty)
            }
            RiverHolySite => operating(city?).any(|d| {
                rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
                    && b.has_any_river(d.plot)
            }),
            HasDistrict(kind) => operating(city?).any(|d| is_kind(d.kind, *kind)),
            HasWorldWonder => {
                let id = city?.id;
                rules
                    .wonders
                    .iter()
                    .any(|d| state.wonder_city(d.kind) == Some(id))
            }
            HasNationalPark => crate::progression::parks::has_tourism(state, city?.id),
            CityTerrainCount(..) | CityCapitalDistance(..) | UnitNearCapital(_) => {
                plots::location(*self, pred)
            }
            FestivalLuxury => {
                let p = plot?;
                let res = rules.resource(b.resource(p)?);
                let theater = c6_core::DistrictKind::TheaterSquare;
                res.class == c6_rules::ResourceClass::Luxury
                    && state.sees_resource(player?, res)
                    && !b.is_improvement_pillaged(p)
                    && b.improvement(p) == Some(res.improvement_on(b.terrain(p)))
                    && (adjacent_district(p, theater)
                        || neighbors(p).any(|n| {
                            b.improvement(n) == Some(c6_core::ImprovementKind::Chateau)
                                && !b.is_improvement_pillaged(n)
                        }))
            }
            AdjacentImprovement(kind) => b
                .geometry()
                .neighbors_raw(city?.plot)
                .into_iter()
                .filter_map(c6_core::PlotId::into_option)
                .any(|p| b.improvement(p) == Some(*kind) && !b.is_improvement_pillaged(p)),
            DivineWind => {
                let p = combat.as_ref()?.defender_plot;
                let tags = definition()?.flags.ability_tags;
                tags.matches(
                    c6_rules::AbilityTags::LAND_TRAINING.or(c6_rules::AbilityTags::ADMIRAL),
                ) && (b.is_coastal_land(p) || b.terrain(p) == c6_rules::Terrain::Coast)
            }
            EstablishedGovernor(g @ c6_rules::GovernorKind::Ibrahim) => {
                let site = city?.id;
                state.players().iter().any(|(_, p)| {
                    p.governor_assignments[*g as usize] == site && p.is_established(*g)
                })
            }
            EstablishedGovernor(g) => {
                player?.governor_assignments[*g as usize] == city?.id && player?.is_established(*g)
            }
            // Local Informants also attaches to foreign hosts.
            EstablishedPromotion(title @ c6_rules::GovernorPromotion::LocalInformants) => {
                let id = city?.id;
                state
                    .players()
                    .iter()
                    .any(|(_, p)| p.alive && p.has_established_promotion(id, *title))
            }
            EstablishedPromotion(title) => player?.has_established_promotion(city?.id, *title),
            EstablishedTitles(n) => {
                let g = player?.governor_at(city?.id)?;
                player?.is_established(g) && player?.governor_title_count(g) >= *n
            }
            HasGovernor => crate::diplomacy::loyalty::city_has_governor(state, city?.id),
            ProducingDistrictType(expected) => {
                matches!(production()?, Item::District {kind,..} if kind==*expected)
            }
            ProducingDistrict(role) => {
                matches!(production()?, Item::District {kind,..} if rules.district(kind).role == *role)
            }
            ProducingNearRiver => match production()? {
                Item::District { plot, .. } => plot.is_some() && b.has_any_river(plot),
                Item::Wonder { kind, plot } => {
                    plot.is_some() && !b.wonder_pillaged(kind) && b.has_any_river(plot)
                }
                _ => false,
            },
            WonderEraBetween(first, last) => {
                matches!(production()?,Item::Wonder {kind,..} if (*first..=*last).contains(&rules.wonder(kind).era))
            }
            WonderEraAtMost(era) => {
                matches!(production()?,Item::Wonder {kind,..} if rules.wonder(kind).era <= *era)
            }
            ProducingBuilding(kind) => {
                production()? == Item::Building(state.mapped_building(owner, *kind))
            }
            ProducingBuildingIn(role) => {
                matches!(production()?, Item::Building(k) if rules.district(rules.building(k).district).role == *role)
            }
            ProducingWeaponProject => {
                matches!(production()?, Item::Project(k) if rules.project(k).weapon.is_some())
            }
            ProducingFloodBarrier => {
                matches!(production()?, Item::Building(k) if rules.building(k).blocks_coastal_flooding)
            }
            ProducingWalls => {
                matches!(production()?, Item::Building(k) if rules.building(k).outer_defense_hp > 0)
            }
            DistrictRole(role) => plot.is_some_and(|plot| {
                let kind = match self.production {
                    Some(crate::state::ProductionItem::District { kind, plot: site })
                        if site == plot =>
                    {
                        Some(kind)
                    }
                    _ => state
                        .board()
                        .district(plot)
                        .and_then(|id| state.districts().get(id))
                        .map(|d| d.kind),
                };
                kind.is_some_and(|k| rules.district(k).role == *role)
            }),
            // Plots
            OnOrAdjacentToCoast => plot
                .or_else(|| city.map(|c| c.plot))
                .is_some_and(|p| on_or_adjacent_to_coast(state, p)),
            VisibleResource => {
                crate::visibility::live_resource_report(state, player?, plot?).is_some()
            }
            NearbyFriendlyUnit(_) | AdjacentFriendlyHoplite | NearFriendlyReligiousUnit => {
                // The Hoplite checks adjacency before attaching its strength bonus.
                let adjacent = matches!(pred, AdjacentFriendlyHoplite);
                let center = if adjacent || matches!(pred, NearFriendlyReligiousUnit) {
                    plot?
                } else {
                    combat?.defender_plot
                };
                b.geometry()
                    .neighborhood(center, 1)
                    .skip(usize::from(adjacent))
                    .flat_map(|p| state.units_at(p))
                    .filter_map(|id| state.units().get(id))
                    .any(|u| {
                        let applies = match pred {
                            NearbyFriendlyUnit(k) => u.kind == *k,
                            AdjacentFriendlyHoplite => {
                                u.kind == c6_core::UnitKind::GreekHoplite
                                    && unit.is_none_or(|subject| subject.id != u.id)
                            }
                            _ => rules
                                .unit(u.kind)
                                .flags
                                .ability_tags
                                .matches(c6_rules::AbilityTags::RELIGIOUS_ALL),
                        };
                        applies
                            && self.observer.is_none_or(|p| {
                                p.id == u.owner || crate::visibility::sees_unit(state, p, u)
                            })
                            && (u.owner == owner
                                || state.same_team(owner, u.owner)
                                || state.living_allies(owner).any(|(ally, _)| ally == u.owner)
                                || state.suzerain(u.owner) == Some(owner))
                    })
            }
            CombatNearFriendlyTerritory(radius) => {
                use crate::movement::borders::{Territory, territory_of};
                b.geometry()
                    .neighborhood(combat?.defender_plot, *radius)
                    .any(|p| territory_of(state, owner, self.owner_at(p)) == Territory::Friendly)
            }
            CombatOnOcean => {
                let p = combat?.defender_plot;
                self.observer
                    .map_or_else(|| b.terrain(p), |o| o.remembered[p.index()].terrain)
                    == c6_rules::Terrain::Ocean
            }
            NearPark | NearOwnedPark => {
                let center = plot?;
                state.parks().iter().any(|park| {
                    (!matches!(pred, NearOwnedPark)
                        || state
                            .cities()
                            .get(park.city)
                            .is_some_and(|c| c.owner == owner))
                        && park
                            .plots
                            .iter()
                            .any(|&p| b.geometry().distance(center, p) <= 2)
                })
            }
            AdjacentFeature(f) => neighbors(plot?).any(|p| b.feature(p) == *f),
            AdjacentNaturalWonder => neighbors(plot?).any(|p| b.natural_wonder(p).is_some()),
            // The internal wonder district survives pillage of the building.
            AdjacentOwnedWonder => {
                let plot = plot?;
                neighbors(plot)
                    .any(|p| b.owner(plot) == b.owner(p) && state.completed_wonder_at(p).is_some())
            }
            AppealAtLeast(n) => crate::progression::parks::appeal(state, plot?) >= *n,
            AdjacentDistrict(kind) => adjacent_district(plot?, *kind),
            NearHolySite(radius) => b
                .geometry()
                .in_radius(plot?, *radius)
                .filter_map(|(p, _)| active_district(p))
                .any(|d| rules.district(d.kind).role == c6_rules::DistrictRole::HolySite),
            OnRiver => b.has_any_river(plot?),
            // Site replacement checks the old type even when pillaged.
            ReplacingImprovement(kind) => b.improvement(plot?) == Some(*kind),
            Improvement(kind) => {
                let plot = plot?;
                b.improvement(plot) == Some(*kind) && !b.is_improvement_pillaged(plot)
            }
            FreshWater => b.has_fresh_water(plot?),
            PlotResource(kind) => b.resource(plot?) == Some(*kind),
            ImprovedResource(class) => {
                let plot = plot?;
                b.improvement(plot).is_some()
                    && !b.is_improvement_pillaged(plot)
                    && b.resource(plot).is_some_and(|id| {
                        let res = rules.resource(id);
                        res.class == *class
                            && ((res.reveal_tech.is_none() && res.reveal_civic.is_none())
                                || self.player.is_some_and(|p| state.sees_resource(p, res)))
                    })
            }
            OldGrowthWoods => {
                let plot = plot?;
                b.feature(plot) == c6_rules::Feature::Woods
                    && !b.has_feature_been_added(plot)
                    && self.player.is_some_and(|player| {
                        crate::economy::actions::can_plant_woods(rules, player)
                    })
            }
            PassableFeature => {
                let plot = plot?;
                b.has_feature(plot) && (b.is_passable_land(plot) || b.is_navigable_water(plot))
            }

            HasNotImproved => b.improvement(plot?).is_none(),
            // PlotUnitFlanked tests different owners, including neutral combatants.
            UnitFlanked => {
                let p = plot?;
                state
                    .units_at(p)
                    .filter_map(|id| state.units().get(id))
                    .filter(|u| rules.unit(u.kind).on_primary_layer())
                    .any(|occupant| {
                        neighbors(p)
                            .flat_map(|n| state.units_at(n))
                            .filter_map(|id| state.units().get(id))
                            .filter(|u| {
                                let d = rules.unit(u.kind);
                                u.owner != occupant.owner
                                    && u.hp > 0
                                    && d.on_primary_layer()
                                    && d.is_combat()
                            })
                            .nth(1)
                            .is_some()
                    })
            }
            InWonderCity(k) => state.wonder_city(*k).is_some_and(|city| {
                self.city
                    .map(|c| c.id)
                    .or_else(|| plot.and_then(|p| state.board().city_owner(p)))
                    == Some(city)
            }),
            NearWonder(k, range) => state
                .wonder_city(*k)
                .and_then(|city| state.cities().get(city))
                .zip(city)
                .is_some_and(|(host, c)| {
                    host.territory.iter().any(|&p| {
                        state.board().wonder(p) == Some(*k)
                            && state.board().geometry().distance(p, c.plot) <= *range
                    })
                }),
            // XP2 tests the battlefield. Attacking inland from a coastal
            // tile does not grant Hojo's bonus (Standard 80811).
            NearCoast => combat
                .as_ref()
                .map(|f| f.defender_plot)
                .or(plot)
                .is_some_and(|p| {
                    state.board().is_coastal_land(p)
                        || state.board().terrain(p) == c6_rules::Terrain::Coast
                }),
            FriendlyTerritory => self
                .movement
                .map(MovementSite::friendly)
                .or_else(|| self.ground.map(|(_, owned)| owned))
                .or(self.friendly)
                .unwrap_or_else(|| plot.is_some_and(|p| b.owner(p) == Some(owner))),
            // Movement uses diplomatic territory even at peace. The unit test checks war.
            EnemyTerritory => self.movement.map_or_else(at_war, MovementSite::enemy),
            AtWarWithPlotOwner => self.movement.map_or_else(at_war, MovementSite::at_war),
            FollowsFoundedReligion | ForeignCityFollowingReligion => {
                let c = self.religious_target()?;
                (c.owner == owner) == matches!(pred, FollowsFoundedReligion)
                    && Some(c.majority_religion()?)
                        == crate::progression::religion::benefits::founder_faith(state, player?)
            }
            // Units
            IndustryUnit(effect) => self.target.is_some_and(|kind| {
                rules
                    .industry
                    .as_ref()
                    .is_some_and(|mode| mode.unit_effects[kind.index()] == Some(*effect))
            }),
            InEscort => {
                unit.is_some_and(|u| u.escort.is_some() && !combat.is_some_and(|c| c.detached))
            }
            GuidedReligiousUnit => unit.is_some_and(|u| {
                crate::progression::religion::guru::guided_in(
                    state,
                    u,
                    plot.unwrap_or(u.plot),
                    self.observer.map(|p| p.id),
                )
            }),
            ReligiousShoreGrant => unit.is_some_and(|u| state.unit_grants(u.id).religious_shores),
            Levied => self
                .unit
                .map(|c| c.id)
                .is_some_and(|id| state.diplomacy().is_levied(id)),
            UnitEraAtMost(era) => crate::combat::unit_era(state, owner, definition()?) <= *era,
            UnitOnVegetation { owned } => {
                movement::unit_ground(state, self) == Some((true, *owned))
            }
            Formation(rank) => unit.map(|u| u.formation) == Some(*rank),
            // AdjustCityAllMilitaryUnitsProduction excludes only civilian
            // formations. Support units qualify even with zero combat strength.
            MilitaryUnit => self
                .target
                .is_some_and(|k| rules.unit(k).formation != c6_rules::FormationClass::Civilian),
            Embarked => unit.is_some_and(|u| u.embarked),
            TrainingClass { class, first, last } => self.target.is_some_and(|kind| {
                let d = rules.unit(kind);
                d.promotion_class == *class
                    && (*first..=*last).contains(&d.training_era(state.start_era()))
            }),
            // Combat
            OpponentFreeCities => self.foreign_player?.kind == crate::state::PlayerKind::FreeCities,
            OpponentAge(age) => self.foreign_player?.ages.age == *age,
            OpponentMinor => self.foreign_player?.kind == PlayerKind::CityState,
            OpponentEraAtLeast(era) => {
                let d = combat?.opponent?;
                d.prereq_tech
                    .map(|t| rules.tech(t).era)
                    .max(d.prereq_civic.map(|c| rules.civic(c).era))
                    .is_some_and(|e| e >= *era)
            }
            CombatOutsideOwnTerritory => self.owner_at(combat?.defender_plot) != Some(owner),
            CombatInFriendlyTerritory => {
                use crate::movement::borders::{Territory, territory_of};
                let territory = self.owner_at(combat?.defender_plot);
                territory_of(state, owner, territory) == Territory::Friendly
            }
            CombatInOrUnitAdjacentToOwned => {
                self.owner_at(combat?.defender_plot) == Some(owner)
                    || (self.owner_at(plot?) != Some(owner)
                        && neighbors(plot?).any(|p| self.owner_at(p) == Some(owner)))
            }
            CombatVsStrongerUnit => combat?.opponent?.melee > definition()?.melee,
            CombatVsCityOrDistrict => combat?.opponent_is_site,
            CombatVsDomain(d) => combat?.opponent?.domain == *d,
            CombatVsFortified => combat?.opponent_fortified,
            CombatVsWounded => combat?.opponent_is_wounded,
            CombatOnHills => movement::combat_ground(self, *combat?).0,
            CombatInWoods => movement::combat_ground(self, *combat?).1 == c6_rules::Feature::Woods,
            CombatOnRoughTerrain => {
                let (hills, feature) = movement::combat_ground(self, *combat?);
                hills || feature.vegetation()
            }
            AttackerOnDefensiveImprovement => {
                let b = state.board();
                !b.is_improvement_pillaged(combat?.attacker_plot)
                    && b.improvement(combat?.attacker_plot)
                        .is_some_and(|k| rules.improvement(k).defense_bonus >= 1)
            }
            CombatVsBarbarian => combat?.opponent_is_barbarian,

            CombatOnDistrictOrCity => self.combat_district(plot?, false),
            DefenderOnDistrict => self.combat_district(combat?.defender_plot, false),
            DefenderOnDefensibleDistrict => self.combat_district(combat?.defender_plot, true),

            // Trade
            InternationalRoute => foreign().is_some(),
            AlliedRoute => state.diplomacy().get(owner, foreign()?).alliance,
            SuzerainRoute => {
                let partner = foreign()?;
                state.suzerain(partner) == Some(owner) || state.suzerain(owner) == Some(partner)
            }
            CityStateRoute => state.players().get(foreign()?)?.kind == PlayerKind::CityState,
            DominantOverPlotOwner => player?.tourism.dominant_over.contains(foreign()?.index()),
            TradingPostInTarget => self.foreign_player.is_some_and(|p| {
                p.cities.iter().any(|&id| {
                    state
                        .cities()
                        .get(id)
                        .is_some_and(|c| c.trading_posts.contains(owner.index()))
                })
            }),
        })
    }
}
impl Evaluation<'_> {
    fn owner_at(&self, plot: PlotId) -> Option<PlayerId> {
        if let Some(observer) = self.observer {
            observer
                .discovered
                .contains(plot.index())
                .then(|| observer.remembered[plot.index()].owner())
                .flatten()
        } else {
            self.state.board().owner(plot)
        }
    }
}

fn completed_districts<'a>(
    state: &'a GameState,
    city: &'a crate::state::City,
) -> impl Iterator<Item = &'a crate::state::District> {
    city.districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| d.completed)
}

impl Evaluation<'_> {
    // Religious combat checks the proposed position, including a projected defender.
    fn religious_target(&self) -> Option<&crate::state::City> {
        let plot = self.plot?;
        let def = self.state.rules().unit(self.unit?.kind);
        if def.formation == c6_rules::FormationClass::Support
            || (def.religious_strength != 0 && !def.flags.requires_inquisition)
        {
            return None;
        }
        if let Some(viewer) = self.observer
            && !viewer.visible.contains(plot.index())
        {
            return None;
        }
        let unit = self.unit?;
        let city = if plot == unit.plot {
            self.state.religious_site(unit)?
        } else {
            self.state.board().city_owner(plot)?
        };
        self.state.cities().get(city)
    }
    fn production_item(&self) -> Option<crate::state::ProductionItem> {
        use crate::state::ProductionItem as Item;
        let state = self.state;
        self.production
            .or_else(|| self.city.and_then(|c| c.active_order()).map(|o| o.item))
            .and_then(|order| match order {
                // Repairs use the same building and zoning multipliers.
                Item::RepairDistrict(id) => state.districts().get(id).map(|d| Item::District {
                    kind: d.kind,
                    plot: d.plot,
                }),
                Item::RepairBuilding(kind) => Some(Item::Building(kind)),
                item => Some(item),
            })
    }

    fn combat_district(&self, plot: PlotId, defensible: bool) -> bool {
        let (rules, state) = (self.state.rules(), self.state);
        // IsDefensible always accepts the city center. The separate
        // PlotHasAnyDistrict and PlotUnitCityHasAnyDistrict requirements
        // default MustBeFunctioning to true, even at a city center.
        let matches_district = |kind, active: bool, garrison: bool| {
            let def = rules.district(kind);
            if defensible {
                def.role == c6_rules::DistrictRole::Center || active && def.defensible && garrison
            } else {
                active
            }
        };
        if let Some(observer) = self.observer
            && !observer.visible.contains(plot.index())
        {
            let m = observer.remembered[plot.index()];
            return m.district_kind.is_some()
                && matches_district(
                    m.district_kind,
                    m.navigation & crate::state::RememberedPlot::DISTRICT_ACTIVE != 0,
                    m.navigation & crate::state::RememberedPlot::NO_GARRISON == 0,
                );
        }
        state
            .board()
            .district(plot)
            .and_then(|id| state.districts().get(id))
            .is_some_and(|d| matches_district(d.kind, d.completed && !d.pillaged, d.max_hp > 0))
    }
}
