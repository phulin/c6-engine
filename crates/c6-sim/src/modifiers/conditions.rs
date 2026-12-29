use super::*;
pub fn predicate_matches(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    pred: &Predicate,
) -> bool {
    let subject_kind = || {
        ctx.target_unit_kind
            .or_else(|| ctx.unit.and_then(|u| state.units().get(u)).map(|u| u.kind))
    };
    // Remembered trade quotes have a known partner but no live plot.
    let partner = || {
        ctx.plot
            .map_or(ctx.foreign_player, |p| state.board().owner(p))
    };
    match pred {
        Predicate::Retired(k) if k.changes_building_yield() => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| c.owner == ctx.player && c.building_legacies.contains(*k as usize)),
        Predicate::Retired(k) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.gp_bonuses.contains(*k as usize)),
        Predicate::Work(kind) => ctx.work == Some(*kind),
        Predicate::Always => true,
        Predicate::IndustryUnit(effect) => ctx.target_unit_kind.is_some_and(|kind| {
            rules
                .industry
                .as_ref()
                .is_some_and(|mode| mode.unit_effects[kind.index()] == Some(*effect))
        }),
        Predicate::CityIndustry(effect) => resources::industry(rules, state, ctx, *effect, false),
        Predicate::CityCorporation(effect) => {
            resources::industry(rules, state, ctx, Some(*effect), true)
        }
        Predicate::CityProduct(product) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.owner == ctx.player
                    && c.works.iter().any(
                        |w| matches!(w.kind, c6_rules::WorkKind::Product(k, _) if k == *product),
                    )
            }),
        Predicate::MajorHandicap { human, min, max } => {
            state.players().get(ctx.player).is_some_and(|p| {
                p.kind == PlayerKind::Major
                    && p.human_difficulty.is_some() == *human
                    && p.difficulty()
                        .is_some_and(|d| (*min as u8..=*max as u8).contains(&(d as u8)))
            })
        }
        Predicate::CityStatePlayer => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.kind == PlayerKind::CityState),
        Predicate::CityStateOfCategory(category) => {
            state.players().get(ctx.player).is_some_and(|p| {
                p.kind == PlayerKind::CityState
                    && p.city_state.is_some_and(|k| k.category() == *category)
            })
        }
        // Player::Stats counts surviving combat units. Formation size and
        // noncombat support units don't contribute extra entries.
        Predicate::CombatUnitsAtLeast(n) => state.players().get(ctx.player).is_some_and(|p| {
            let count = usize::from(*n);
            p.units
                .iter()
                .filter_map(|&id| state.units().get(id))
                .filter(|u| u.hp > 0 && rules.unit(u.kind).is_combat())
                .take(count)
                .count()
                == count
        }),
        Predicate::ReceivesCityStateBonus(kind) => match ctx.prior_city_state_bonus {
            Some((minor, enabled)) if minor == *kind => enabled,
            _ => state.has_city_state_bonus(ctx.player, *kind),
        },
        Predicate::PlayerEraAtLeast(era) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.era >= *era),
        Predicate::OnOrAdjacentToCoast => ctx
            .plot
            .or_else(|| {
                ctx.city
                    .and_then(|id| state.cities().get(id))
                    .map(|c| c.plot)
            })
            .is_some_and(|p| on_or_adjacent_to_coast(state, p)),
        Predicate::VisibleResource => ctx.plot.is_some_and(|plot| {
            state.players().get(ctx.player).is_some_and(|player| {
                crate::visibility::live_resource_report(rules, state, player, plot).is_some()
            })
        }),
        Predicate::OwnedFeatureWithinThree(feature) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                let b = state.board();
                b.geometry()
                    .city_plots(c.plot)
                    .any(|p| b.owner(p) == Some(c.owner) && b.feature(p) == *feature)
            }),
        Predicate::AtPeaceWithAllMajors => !state.players().iter().any(|(id, p)| {
            p.alive
                && p.kind == c6_state::PlayerKind::Major
                && id != ctx.player
                && state.is_at_war(ctx.player, id)
        }),
        Predicate::HasWorldWonder => ctx.city.is_some_and(|city| {
            rules
                .wonders
                .iter()
                .any(|d| state.wonder_city(d.kind) == Some(city))
        }),
        Predicate::NearbyFriendlyUnit(kind) => {
            ctx.plot.is_some_and(|p| {
                state.units().iter().any(|(_, u)| {
                    u.kind == *kind
                        && state.board().geometry().distance(p, u.plot) <= 1
                        && (u.owner == ctx.player
                            || state
                                .living_allies(ctx.player)
                                .any(|(ally, _)| ally == u.owner)
                            || (state.players().get(u.owner).is_some_and(|other| {
                                other.kind == c6_state::PlayerKind::CityState
                            }) && state.suzerain(u.owner) == Some(ctx.player)))
                })
            })
        }
        Predicate::InWonderCity(k) => state.wonder_city(*k).is_some_and(|city| {
            ctx.city
                .or_else(|| ctx.plot.and_then(|p| state.board().city_owner(p)))
                == Some(city)
        }),
        Predicate::NearWonder(k, range) => state
            .wonder_city(*k)
            .and_then(|city| state.cities().get(city))
            .zip(ctx.city.and_then(|id| state.cities().get(id)))
            .is_some_and(|(host, c)| {
                host.territory.iter().any(|&p| {
                    state.board().wonder(p) == Some(*k)
                        && state.board().geometry().distance(p, c.plot) <= *range
                })
            }),
        Predicate::Not(p) => !predicate_matches(rules, state, ctx, p),
        Predicate::HasNationalPark => ctx
            .city
            .is_some_and(|city| crate::progression::parks::has_tourism(rules, state, city)),
        Predicate::AdjacentFeature(_)
        | Predicate::AdjacentTerrain(_)
        | Predicate::AdjacentNaturalWonder
        | Predicate::AdjacentOwnedWonder => ctx.plot.is_some_and(|plot| {
            let b = state.board();
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|n| match pred {
                    Predicate::AdjacentFeature(f) => b.feature(n) == *f,
                    Predicate::AdjacentTerrain(t) => b.terrain(n) == *t,
                    Predicate::AdjacentNaturalWonder => b.natural_wonder(n).is_some(),
                    Predicate::AdjacentOwnedWonder => {
                        // PlotAdjacentToWonder tests damage on the internal
                        // district, which survives pillage of the building.
                        b.owner(plot) == b.owner(n) && state.completed_wonder_at(n).is_some()
                    }
                    _ => unreachable!(),
                })
        }),
        Predicate::AppealAtLeast(n) => ctx
            .plot
            .is_some_and(|p| crate::progression::parks::appeal(rules, state, p) >= *n),
        Predicate::InEscort => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| u.escort.is_some() && !ctx.combat.is_some_and(|c| c.detached)),
        Predicate::DistrictNearShallowWater(kind) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|city| {
                city.districts
                    .iter()
                    .filter_map(|&id| state.districts().get(id))
                    .any(|d| {
                        d.completed
                            && !d.pillaged
                            && (d.kind == *kind || rules.district(d.kind).replaces == Some(*kind))
                            && state
                                .board()
                                .geometry()
                                .neighbors_raw(d.plot)
                                .into_iter()
                                .filter_map(|p| p.into_option())
                                .any(|p| state.board().terrain(p) == c6_rules::Terrain::Coast)
                    })
            }),
        Predicate::GuidedReligiousUnit => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| {
                crate::progression::religion::guru::guided_in(
                    rules,
                    state,
                    u,
                    ctx.plot.unwrap_or(u.plot),
                    ctx.aura_observer,
                )
            }),
        Predicate::ReligiousUnit => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| rules.unit(u.kind).religious_strength > 0),
        Predicate::AdjacentDistrict(kind) => ctx.plot.is_some_and(|plot| {
            state
                .board()
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(|p| p.into_option())
                .filter_map(|p| {
                    state
                        .board()
                        .district(p)
                        .and_then(|id| state.districts().get(id))
                })
                .any(|d| {
                    d.completed
                        && !d.pillaged
                        && (d.kind == *kind || rules.district(d.kind).replaces == Some(*kind))
                })
        }),
        Predicate::NearHolySite(radius) => ctx.plot.is_some_and(|plot| {
            state
                .board()
                .geometry()
                .in_radius(plot, *radius)
                .filter_map(|(p, _)| {
                    state
                        .board()
                        .district(p)
                        .and_then(|id| state.districts().get(id))
                })
                .any(|d| {
                    d.completed
                        && !d.pillaged
                        && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
                })
        }),
        Predicate::FounderWorshipBuilding => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.majority_religion()
                    .and_then(|id| state.religions().get(id))
                    .filter(|r| r.founder == c.owner)
                    .and_then(|r| r.worship)
                    .and_then(|id| rules.belief(id).worship_building)
                    .is_some_and(|b| c.has_building(b))
            }),
        Predicate::HasWorshipBuilding => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.buildings
                    .iter_ones()
                    .any(|i| rules.buildings[i].worship && !c.pillaged_buildings.contains(i))
            }),
        Predicate::FoundedByAnotherPlayer => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| c.original_owner != c.owner),
        Predicate::FoundedCoastalHomeContinent => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.owner == c.original_owner
                    && state.board().is_coastal_land(c.plot)
                    && state.players().get(c.owner).is_some_and(|p| {
                        p.home_continent.or_else(|| {
                            state
                                .cities()
                                .get(p.original_capital)
                                .map(|home| state.board().continent(home.plot))
                        }) == Some(state.board().continent(c.plot))
                    })
            }),
        Predicate::ForeignContinentCity => ctx
            .city
            .and_then(|city| state.cities().get(city))
            .is_some_and(|c| {
                state.players().get(c.owner).is_some_and(|p| {
                    state.cities().get(p.capital).is_some()
                        && p.home_continent
                            .is_some_and(|home| home != state.board().continent(c.plot))
                })
            }),
        Predicate::CityTerrainCount(..)
        | Predicate::CityCapitalDistance(..)
        | Predicate::UnitNearCapital(_) => plots::location(state, ctx, pred),
        Predicate::UnitOnHomeContinent => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|unit| {
                state
                    .players()
                    .get(unit.owner)
                    .and_then(|p| p.home_continent)
                    == Some(state.board().continent(unit.plot))
            }),
        Predicate::HomeContinent => state
            .players()
            .get(ctx.player)
            .and_then(|p| state.cities().get(p.capital))
            .zip(
                ctx.combat
                    .map(|f| f.defender_plot)
                    .or(ctx.plot)
                    .or_else(|| {
                        ctx.city
                            .and_then(|id| state.cities().get(id))
                            .map(|c| c.plot)
                    }),
            )
            .is_some_and(|(c, p)| state.board().continent(p) == state.board().continent(c.plot)),
        Predicate::AlliedRoute | Predicate::SuzerainRoute | Predicate::CityStateRoute => partner()
            .is_some_and(|other| {
                other != ctx.player
                    && match pred {
                        Predicate::Retired(k) => state
                            .players()
                            .get(ctx.player)
                            .is_some_and(|p| p.gp_bonuses.contains(*k as usize)),
                        Predicate::AlliedRoute => state.diplomacy().get(ctx.player, other).alliance,
                        Predicate::SuzerainRoute => {
                            state.suzerain(other) == Some(ctx.player)
                                || state.suzerain(ctx.player) == Some(other)
                        }
                        _ => state
                            .players()
                            .get(other)
                            .is_some_and(|p| p.kind == PlayerKind::CityState),
                    }
            }),
        Predicate::DominantOverPlotOwner => partner()
            .zip(state.players().get(ctx.player))
            .is_some_and(|(target, p)| {
                target != ctx.player && p.tourism.dominant_over.contains(target.index())
            }),
        Predicate::IncomingTradeBonus(level) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| c.incoming_trade_bonuses >= *level),
        Predicate::InternationalRoute => partner().is_some_and(|other| other != ctx.player),
        Predicate::CityOnCoast => ctx
            .city
            .and_then(|c| state.cities().get(c))
            .is_some_and(|c| state.board().is_coastal_land(c.plot)),
        // XP2 tests the battlefield. Attacking inland from a coastal
        // tile does not grant Hojo's bonus (Standard 80811).
        Predicate::NearCoast => ctx
            .combat
            .as_ref()
            .map(|f| f.defender_plot)
            .or(ctx.plot)
            .is_some_and(|p| {
                state.board().is_coastal_land(p)
                    || state.board().terrain(p) == c6_rules::Terrain::Coast
            }),
        Predicate::OnRiver => ctx.plot.is_some_and(|p| state.board().has_any_river(p)),
        Predicate::Levied => ctx.unit.is_some_and(|id| state.diplomacy().is_levied(id)),
        Predicate::OpponentAge(age) => ctx
            .combat
            .and_then(|f| f.opponent_owner)
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.ages.age == *age),
        Predicate::OpponentMinor => ctx
            .combat
            .and_then(|f| f.opponent_owner)
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.kind == PlayerKind::CityState),
        Predicate::OpponentEraAtLeast(era) => ctx
            .combat
            .and_then(|c| c.opponent_era)
            .is_some_and(|e| e >= *era),
        Predicate::CombatInFriendlyTerritory => ctx.combat.is_some_and(|c| {
            use crate::movement::borders::{Territory, territory_of};
            let owner = if let Some(observer) = c.observer.and_then(|id| state.players().get(id)) {
                observer
                    .discovered
                    .contains(c.defender_plot.index())
                    .then(|| observer.remembered[c.defender_plot.index()].owner())
                    .flatten()
            } else {
                state.board().owner(c.defender_plot)
            };
            territory_of(state, ctx.player, owner) == Territory::Friendly
        }),
        Predicate::CombatNearOwned(radius) => ctx.combat.is_some_and(|c| {
            state
                .board()
                .geometry()
                .neighborhood(c.defender_plot, *radius)
                .any(|p| {
                    if let Some(observer) = c.observer.and_then(|id| state.players().get(id)) {
                        observer.discovered.contains(p.index())
                            && observer.remembered[p.index()].owner() == Some(ctx.player)
                    } else {
                        state.board().owner(p) == Some(ctx.player)
                    }
                })
        }),
        Predicate::DifferentReligion => {
            let religion = |id| {
                state.players().get(id).and_then(|p| {
                    p.religion
                        .or_else(|| crate::progression::culture::majority_religion(state, p))
                })
            };
            ctx.combat
                .and_then(|c| c.opponent_owner)
                .and_then(religion)
                .zip(religion(ctx.player))
                .is_some_and(|(a, b)| a != b)
        }
        Predicate::HasNotImproved => ctx
            .plot
            .is_some_and(|p| state.board().improvement(p).is_none()),
        Predicate::HappyCity => ctx
            .city
            .is_some_and(|id| crate::economy::city_net_amenities(rules, state, id) >= 3),
        Predicate::UnitType(k) => {
            ctx.target_unit_kind.or_else(|| {
                ctx.unit
                    .and_then(|id| state.units().get(id))
                    .map(|u| u.kind)
            }) == Some(*k)
        }
        Predicate::GpClass(k) => ctx.great_person == Some(*k),
        Predicate::MilitaryAdvisory(support) => state.congress().resolutions.iter().any(|r| {
            r.support == *support
                && matches!(r.target,c6_state::congress::Target::Units(class)
                if ctx.target_unit_kind.is_some_and(|k| rules.unit(k).promotion_class == class))
        }),
        Predicate::Patronage(support) => {
            crate::diplomacy::congress::major_effects(state, ctx.player).is_some_and(|c| {
                c.resolutions.iter().any(|r| {
                    r.support == *support
                        && matches!(r.target,c6_state::congress::Target::GreatPeople(class)
                if ctx.great_person == Some(class))
                })
            })
        }
        Predicate::Alliance(kind) => partner().is_some_and(|other| {
            state.diplomacy().get(ctx.player, other).alliance_kind == Some(*kind)
        }),
        Predicate::MilitaryAllianceProduction => ctx.target_unit_kind.is_some_and(|kind| {
            rules.unit(kind).formation != c6_rules::FormationClass::Civilian
                && state
                    .ally_at_level(ctx.player, c6_rules::Alliance::Military, 2)
                    .is_some_and(|ally| {
                        state.players().iter().any(|(other, p)| {
                            p.alive
                                && p.kind == c6_state::PlayerKind::Major
                                && (state.is_at_war(ctx.player, other)
                                    || state.is_at_war(ally, other))
                        })
                    })
        }),
        Predicate::CulturalAllianceRoute => ctx.city.is_some_and(|city| {
            state
                .ally_at_level(ctx.player, c6_rules::Alliance::Cultural, 2)
                .is_some_and(|ally| {
                    state.trade_routes().iter().any(|(_, route)| {
                        route.origin == city
                            && state
                                .cities()
                                .get(route.destination)
                                .is_some_and(|dest| dest.owner == ally)
                    })
                })
        }),
        Predicate::SharedResearch => state
            .ally_at_level(ctx.player, c6_rules::Alliance::Research, 3)
            .and_then(|id| state.players().get(id))
            .zip(state.players().get(ctx.player))
            .is_some_and(|(ally, p)| {
                p.current_tech == ally.current_tech
                    || p.current_tech.is_some_and(|tech| ally.has_tech(tech))
                    || ally.current_tech.is_some_and(|tech| p.has_tech(tech))
            }),
        Predicate::CommonMilitaryEnemy => ctx.foreign_player.is_some_and(|enemy| {
            state
                .players()
                .get(enemy)
                .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
                && state.is_at_war(ctx.player, enemy)
                && state.living_allies(ctx.player).any(|(other, kind)| {
                    kind == c6_rules::Alliance::Military && state.is_at_war(other, enemy)
                })
        }),
        Predicate::Age(age) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.ages.age == *age),
        Predicate::RecentCityCapture(duration) => state
            .players()
            .get(ctx.player)
            .and_then(|p| p.city_captured_turn)
            .is_some_and(|turn| turn > 0 && state.turn().saturating_sub(turn) <= *duration),
        Predicate::RecentLiberationWar
        | Predicate::RecentTerritorialWar
        | Predicate::RecentSurpriseWar
        | Predicate::RecentWarReceived
        | Predicate::RecentCityLiberation => state
            .players()
            .get(ctx.player)
            .and_then(|p| match pred {
                Predicate::RecentLiberationWar => p.liberation_war_turn,
                Predicate::RecentTerritorialWar => p.territorial_war_turn,
                Predicate::RecentSurpriseWar => p.surprise_war_turn,
                Predicate::RecentWarReceived => p.war_received_turn,
                _ => p.city_liberated_turn,
            })
            .is_some_and(|turn| turn > 0 && state.turn().saturating_sub(turn) <= 10),
        Predicate::GoldenDedication(d) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.ages.age.is_golden() && p.ages.dedications.contains(*d as usize)),
        Predicate::Builder | Predicate::Settler => ctx
            .target_unit_kind
            .or_else(|| {
                ctx.unit
                    .and_then(|id| state.units().get(id))
                    .map(|u| u.kind)
            })
            .is_some_and(|kind| {
                let flags = rules.unit(kind).flags;
                if matches!(pred, Predicate::Builder) {
                    flags.can_improve
                } else {
                    flags.can_found_city
                }
            }),
        Predicate::UnitOnVegetation { owned } => {
            movement::unit_ground(state, ctx) == Some((true, *owned))
        }
        Predicate::FriendlyTerritory => ctx.friendly_territory.unwrap_or_else(|| {
            ctx.plot
                .is_some_and(|p| state.board().owner(p) == Some(ctx.player))
        }),
        Predicate::EstablishedGovernor(g) => ctx
            .city
            .zip(state.players().get(ctx.player))
            .is_some_and(|(city, p)| {
                p.governor_assignments[*g as usize] == city && p.is_established(*g)
            }),
        // Local Informants attaches to the assigned city, including a
        // foreign host. SubjectStackLimit=1 even with several visitors.
        Predicate::EstablishedPromotion(title @ c6_rules::GovernorPromotion::LocalInformants) => {
            ctx.city.is_some_and(|city| {
                state
                    .players()
                    .iter()
                    .any(|(_, p)| p.alive && p.has_established_promotion(city, *title))
            })
        }
        Predicate::EstablishedPromotion(title) => ctx
            .city
            .zip(state.players().get(ctx.player))
            .is_some_and(|(city, p)| p.has_established_promotion(city, *title)),
        Predicate::EstablishedTitles(n) => ctx
            .city
            .zip(state.players().get(ctx.player))
            .is_some_and(|(city, p)| {
                p.governor_at(city)
                    .is_some_and(|g| p.is_established(g) && p.governor_title_count(g) >= *n)
            }),
        Predicate::HasGovernor => ctx
            .city
            .is_some_and(|cid| crate::diplomacy::loyalty::city_has_governor(state, cid)),
        Predicate::SpecialtyDistricts(n) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.districts
                    .iter()
                    .filter_map(|&id| state.districts().get(id))
                    .filter(|d| d.completed && !d.pillaged && rules.district(d.kind).specialty)
                    .take(*n as usize)
                    .count()
                    == *n as usize
            }),
        Predicate::PopulationAtLeast(n) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| c.population >= *n),
        Predicate::AdjacencyAtLeast(n) => ctx.adjacency >= *n,
        Predicate::EnemyTerritory | Predicate::AtWarWithPlotOwner => {
            movement::enemy_territory(state, ctx, pred)
        }
        Predicate::HasGarrison => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                crate::economy::center_arrival(state, c).is_some()
                    || crate::economy::garrisons(rules, state, c, None)
                        .next()
                        .is_some()
            }),
        Predicate::ProducingBuildingIn(_)
        | Predicate::ProducingWeaponProject
        | Predicate::ProducingWalls
        | Predicate::ProducingFloodBarrier
        | Predicate::WonderEraAtMost(_)
        | Predicate::ProducingDistrict(_)
        | Predicate::ProducingDistrictType(_)
        | Predicate::ProducingNearRiver
        | Predicate::WonderEraBetween(_, _) => ctx
            .production
            .or_else(|| {
                ctx.city
                    .and_then(|id| state.cities().get(id))
                    .and_then(|c| c.active_order())
                    .map(|o| o.item)
            })
            .and_then(|order| match order {
                // Repairs use the same building and zoning multipliers.
                c6_state::ProductionItem::RepairDistrict(id) => {
                    state
                        .districts()
                        .get(id)
                        .map(|d| c6_state::ProductionItem::District {
                            kind: d.kind,
                            plot: d.plot,
                        })
                }
                c6_state::ProductionItem::RepairBuilding(kind) => {
                    Some(c6_state::ProductionItem::Building(kind))
                }
                item => Some(item),
            })
            .is_some_and(|item| match (pred, item) {
                (
                    Predicate::ProducingDistrictType(expected),
                    c6_state::ProductionItem::District { kind, .. },
                ) => kind == *expected,
                (
                    Predicate::ProducingDistrict(role),
                    c6_state::ProductionItem::District { kind, .. },
                ) => rules.district(kind).role == *role,
                (
                    Predicate::ProducingNearRiver,
                    c6_state::ProductionItem::District { plot, .. },
                ) => plot.is_some() && state.board().has_any_river(plot),
                (
                    Predicate::ProducingNearRiver,
                    c6_state::ProductionItem::Wonder { kind, plot },
                ) => {
                    plot.is_some()
                        && !state.board().wonder_pillaged(kind)
                        && state.board().has_any_river(plot)
                }
                (
                    Predicate::WonderEraBetween(a, b),
                    c6_state::ProductionItem::Wonder { kind, .. },
                ) => (*a..=*b).contains(&rules.wonder(kind).era),
                (Predicate::ProducingBuildingIn(role), c6_state::ProductionItem::Building(k)) => {
                    rules.district(rules.building(k).district).role == *role
                }
                (Predicate::ProducingWeaponProject, c6_state::ProductionItem::Project(k)) => {
                    rules.project(k).weapon.is_some()
                }
                (Predicate::ProducingFloodBarrier, c6_state::ProductionItem::Building(k)) => {
                    rules.building(k).blocks_coastal_flooding
                }
                (Predicate::ProducingWalls, c6_state::ProductionItem::Building(k)) => {
                    rules.building(k).outer_defense_hp > 0
                }
                (
                    Predicate::WonderEraAtMost(era),
                    c6_state::ProductionItem::Wonder { kind, .. },
                ) => rules.wonder(kind).era <= *era,
                _ => false,
            }),
        Predicate::SpreadsReligion => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| rules.unit(u.kind).flags.can_spread_religion),
        Predicate::CityPowered => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| crate::economy::power::fully_powered(rules, state, c)),
        Predicate::Formation(rank) => {
            ctx.unit
                .and_then(|id| state.units().get(id))
                .map(|u| u.formation)
                .or(ctx.delayed_formation)
                == Some(*rank)
        }
        // Site replacement checks the old type even when pillaged.
        Predicate::ReplacingImprovement(kind) => {
            ctx.plot.and_then(|p| state.board().improvement(p)) == Some(*kind)
        }
        Predicate::Improvement(kind) => ctx.plot.is_some_and(|plot| {
            state.board().improvement(plot) == Some(*kind)
                && !state.board().is_improvement_pillaged(plot)
        }),
        Predicate::FreshWater => ctx.plot.is_some_and(|p| state.board().has_fresh_water(p)),
        Predicate::PlotResource(kind) => {
            ctx.plot.and_then(|p| state.board().resource(p)) == Some(*kind)
        }
        Predicate::ImprovedResource(class) => ctx.plot.is_some_and(|plot| {
            let b = state.board();
            b.improvement(plot).is_some()
                && !b.is_improvement_pillaged(plot)
                && b.resource(plot).is_some_and(|id| {
                    let res = rules.resource(id);
                    res.class == *class
                        && ((res.reveal_tech.is_none() && res.reveal_civic.is_none())
                            || state
                                .players()
                                .get(ctx.player)
                                .is_some_and(|p| state.sees_resource(p, res)))
                })
        }),
        // AdjustCityAllMilitaryUnitsProduction excludes only civilian
        // formations. Support units qualify even with zero combat strength.
        Predicate::MilitaryUnit => ctx
            .target_unit_kind
            .is_some_and(|k| rules.unit(k).formation != c6_rules::FormationClass::Civilian),
        // City Patron Goddess sets MustBeFunctioning=false on its inverse
        // requirement. Pillaging the first district cannot restore the bonus.
        Predicate::NoSpecialtyDistrict => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                !c.districts
                    .iter()
                    .filter_map(|&id| state.districts().get(id))
                    .any(|d| d.completed && rules.district(d.kind).specialty)
            }),
        Predicate::RiverHolySite => {
            ctx.city
                .and_then(|id| state.cities().get(id))
                .is_some_and(|c| {
                    c.districts
                        .iter()
                        .filter_map(|&id| state.districts().get(id))
                        .any(|d| {
                            d.completed
                                && !d.pillaged
                                && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
                                && state.board().has_any_river(d.plot)
                        })
                })
        }
        Predicate::DistrictRole(role) => ctx.plot.is_some_and(|plot| {
            let kind = match ctx.production {
                Some(c6_state::ProductionItem::District { kind, plot: site }) if site == plot => {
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
        Predicate::FollowsFoundedReligion | Predicate::ForeignCityFollowingReligion => ctx
            // UnitNearReligiousCity follows the subject's position, including
            // a projected defender. CLASS_RELIGIOUS excludes Inquisitors.
            .plot
            .filter(|plot| {
                ctx.target_unit_kind.is_some_and(|kind| {
                    let def = rules.unit(kind);
                    def.formation != c6_rules::FormationClass::Support
                        && (def.religious_strength == 0 || def.flags.requires_inquisition)
                }) && ctx.combat.is_some_and(|c| {
                    c.observer.is_none_or(|id| {
                        state
                            .players()
                            .get(id)
                            .is_some_and(|p| p.visible.contains(plot.index()))
                    })
                })
            })
            .and_then(|plot| state.board().city_owner(plot))
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                (c.owner == ctx.player) == matches!(pred, Predicate::FollowsFoundedReligion)
                    && c.majority_religion().is_some_and(|rid| {
                        state
                            .players()
                            .get(ctx.player)
                            .is_some_and(|p| p.religion == Some(rid))
                    })
            }),
        Predicate::CityLoyalty { min, max } => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| (*min..=*max).contains(&c.loyalty)),
        Predicate::TradingPostInTarget => ctx
            .foreign_player
            .and_then(|id| state.players().get(id))
            .is_some_and(|p| {
                p.cities.iter().any(|&id| {
                    state
                        .cities()
                        .get(id)
                        .is_some_and(|c| c.trading_posts.contains(ctx.player.index()))
                })
            }),
        Predicate::HasCapital => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.capital.is_some()),
        Predicate::IsCapital => ctx.city.is_some_and(|cid| {
            state
                .players()
                .get(ctx.player)
                .is_some_and(|p| p.capital == cid)
        }),
        Predicate::AtWar => !state.diplomacy().war_mask(ctx.player).is_empty(),
        Predicate::Embarked => ctx
            .unit
            .and_then(|id| state.units().get(id))
            .is_some_and(|u| u.embarked),
        // HasGovernmentTierBuilding checks possession, not operability.
        Predicate::HasGovernmentBuildingTier(tier) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                c.buildings
                    .iter_ones()
                    .any(|i| rules.buildings[i].government_tier == *tier)
            }),
        Predicate::HasDistrict(kind) => ctx
            .city
            .and_then(|cid| state.cities().get(cid))
            .is_some_and(|c| {
                c.districts.iter().any(|&did| {
                    state.districts().get(did).is_some_and(|d| {
                        (d.kind == *kind || rules.district(d.kind).replaces == Some(*kind))
                            && d.completed
                            && !d.pillaged
                    })
                })
            }),
        Predicate::HasExactBuilding(kind) => ctx
            .city
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| c.has_operating_building(*kind)),
        Predicate::HasBuilding(kind) => ctx
            .city
            .and_then(|cid| state.cities().get(cid))
            .is_some_and(|c| {
                c.has_operating_building(*kind)
                    || rules
                        .leader(state.players().get(ctx.player).and_then(|p| p.leader))
                        .is_some_and(|l| c.has_operating_building(l.building(*kind)))
            }),
        Predicate::HasTech(tech) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.has_tech(*tech)),
        Predicate::HasCivic(civic) => state
            .players()
            .get(ctx.player)
            .is_some_and(|p| p.has_civic(*civic)),
        Predicate::Terrain(t) => ctx.plot.is_some_and(|p| state.board().terrain(p) == *t),
        Predicate::OldGrowthWoods => ctx.plot.is_some_and(|p| {
            state.board().feature(p) == c6_rules::Feature::Woods
                && !state.board().has_feature_been_added(p)
                && state
                    .players()
                    .get(ctx.player)
                    .is_some_and(|player| crate::economy::actions::can_plant_woods(rules, player))
        }),
        Predicate::PassableFeature => ctx.plot.is_some_and(|p| {
            let b = state.board();
            b.has_feature(p) && (b.is_passable_land(p) || b.is_navigable_water(p))
        }),
        Predicate::Feature(f) => ctx.plot.is_some_and(|p| state.board().feature(p) == *f),
        Predicate::Hills => ctx.plot.is_some_and(|p| state.board().is_hills(p)),
        Predicate::CombatUnit => subject_kind().is_some_and(|k| rules.unit(k).is_combat()),
        Predicate::UnitDomain(dom) => subject_kind().is_some_and(|k| rules.unit(k).domain == *dom),
        Predicate::AbilityTags(_) | Predicate::CavalryAbilityClass => {
            subject_kind().is_some_and(|k| match pred {
                Predicate::AbilityTags(tags) => rules.unit(k).flags.ability_tags.matches(*tags),
                _ => rules.unit(k).cavalry_ability_class(),
            })
        }
        Predicate::UnitClass(cls) | Predicate::PromotionClass(cls) => {
            let kind = subject_kind();
            kind.is_some_and(|k| {
                let unit = rules.unit(k);
                if matches!(pred, Predicate::PromotionClass(_)) {
                    unit.promotion_class == *cls
                } else {
                    unit.class == *cls
                }
            })
        }
        Predicate::TrainingClass { class, first, last } => {
            ctx.target_unit_kind.is_some_and(|kind| {
                let d = rules.unit(kind);
                d.promotion_class == *class
                    && (*first..=*last).contains(&d.training_era(state.start_era()))
            })
        }
        Predicate::UnitEraAtMost(era) => {
            let kind = subject_kind();
            kind.is_some_and(|k| crate::combat::unit_era(state, ctx.player, rules.unit(k)) <= *era)
        }
        // PlotUnitFlanked tests different owners, including neutral combatants.
        Predicate::UnitFlanked => ctx.plot.is_some_and(|plot| {
            state
                .units()
                .iter()
                .filter(|(_, other)| {
                    let d = rules.unit(other.kind);
                    other.owner != ctx.player
                        && other.hp > 0
                        && d.on_primary_layer()
                        && d.is_combat()
                        && state.board().geometry().distance(plot, other.plot) == 1
                })
                .nth(1)
                .is_some()
        }),
        // PlayerIsSuzerainOfX checks the actual envoy leader, independently
        // of economic alliance sharing for a minor's regular bonus.
        Predicate::SuzerainOf(city) => state.players().iter().any(|(id, p)| {
            p.alive
                && p.kind == c6_state::PlayerKind::CityState
                && p.city_state == Some(*city)
                && state.suzerain(id) == Some(ctx.player)
        }),
        Predicate::CombatAttacking => ctx.combat.is_some_and(|c| c.attacking),
        Predicate::CombatDefending => ctx.combat.is_some_and(|c| !c.attacking),
        Predicate::CombatMethod(m) => ctx.combat.is_some_and(|c| c.method == Some(*m)),
        Predicate::CombatVsAntiAir => ctx.combat.is_some_and(|c| c.opponent_anti_air),
        Predicate::CombatVsUnitClass(cls) => {
            ctx.combat.is_some_and(|c| c.opponent_class == Some(*cls))
        }
        Predicate::CombatVsStrongerUnit => ctx.combat.is_some_and(|c| c.opponent_is_stronger),
        Predicate::CombatVsCityOrDistrict => ctx.combat.is_some_and(|c| c.opponent_is_site),
        Predicate::CombatVsDomain(d) => ctx.combat.is_some_and(|c| c.opponent_domain == Some(*d)),
        Predicate::CombatVsFortified => ctx.combat.is_some_and(|c| c.opponent_fortified),
        Predicate::CombatVsWounded => ctx.combat.is_some_and(|c| c.opponent_is_wounded),
        Predicate::CombatOnRoughTerrain | Predicate::CombatOnHills | Predicate::CombatInWoods => {
            ctx.combat
                .is_some_and(|c| movement::combat_ground(state, c, pred))
        }
        Predicate::CombatOnDistrictOrCity
        | Predicate::DefenderOnDistrict
        | Predicate::DefenderOnDefensibleDistrict => {
            let plot = if matches!(pred, Predicate::CombatOnDistrictOrCity) {
                ctx.plot
            } else {
                ctx.combat.map(|c| c.defender_plot)
            };
            // IsDefensible always accepts the city center. The separate
            // PlotHasAnyDistrict and PlotUnitCityHasAnyDistrict requirements
            // default MustBeFunctioning to true, even at a city center.
            let matches_district = |kind, active: bool, garrison: bool| {
                let def = rules.district(kind);
                if matches!(pred, Predicate::DefenderOnDefensibleDistrict) {
                    def.role == c6_rules::DistrictRole::Center
                        || active && def.defensible && garrison
                } else {
                    active
                }
            };
            if let Some(p) = plot
                && let Some(observer) = ctx
                    .combat
                    .and_then(|c| c.observer)
                    .and_then(|id| state.players().get(id))
                && !observer.visible.contains(p.index())
            {
                let m = observer.remembered[p.index()];
                return m.district_kind.is_some()
                    && matches_district(
                        m.district_kind,
                        m.navigation & c6_state::RememberedPlot::DISTRICT_ACTIVE != 0,
                        m.navigation & c6_state::RememberedPlot::NO_GARRISON == 0,
                    );
            }
            plot.and_then(|p| state.board().district(p))
                .and_then(|id| state.districts().get(id))
                .is_some_and(|d| matches_district(d.kind, d.completed && !d.pillaged, d.max_hp > 0))
        }
        Predicate::AttackerOnDefensiveImprovement => ctx.combat.is_some_and(|c| {
            let b = state.board();
            !b.is_improvement_pillaged(c.attacker_plot)
                && b.improvement(c.attacker_plot)
                    .is_some_and(|k| rules.improvement(k).defense_bonus >= 1)
        }),
        Predicate::CombatVsBarbarian => ctx.combat.is_some_and(|c| c.opponent_is_barbarian),
        Predicate::All(list) => list.iter().all(|p| predicate_matches(rules, state, ctx, p)),
        Predicate::Any(list) => list.iter().any(|p| predicate_matches(rules, state, ctx, p)),
    }
}
