use super::*;
pub fn predicate_matches(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    pred: &Predicate,
) -> bool {
    use Predicate::*;
    let city = || ctx.city.get(state);
    let unit = || ctx.unit.get(state);
    let player = || ctx.player_in(state);
    let definition = || ctx.unit.kind(state).map(|kind| rules.unit(kind));
    let plot = ctx.plot.id;
    let combat = ctx.combat.as_ref();
    match pred {
        // Composition
        Always => true,
        Not(p) => !predicate_matches(rules, state, ctx, p),
        All(list) => list.iter().all(|p| predicate_matches(rules, state, ctx, p)),
        Any(list) => list.iter().any(|p| predicate_matches(rules, state, ctx, p)),

        // Players
        Retired(k) if k.changes_building_yield() => city()
            .is_some_and(|c| c.owner == ctx.player && c.building_legacies.contains(*k as usize)),
        Retired(k) => player().is_some_and(|p| p.gp_bonuses.contains(*k as usize)),
        MajorHandicap { human, min, max } => player().is_some_and(|p| {
            p.kind == PlayerKind::Major
                && p.human_difficulty.is_some() == *human
                && p.difficulty()
                    .is_some_and(|d| (*min as u8..=*max as u8).contains(&(d as u8)))
        }),
        CityStatePlayer => player().is_some_and(|p| p.kind == PlayerKind::CityState),
        CityStateOfCategory(category) => player().is_some_and(|p| {
            p.kind == PlayerKind::CityState
                && p.city_state.is_some_and(|k| k.category() == *category)
        }),
        // Player::Stats counts surviving combat units. Formation size and
        // noncombat support units don't contribute extra entries.
        CombatUnitsAtLeast(n) => player().is_some_and(|p| {
            let count = usize::from(*n);
            p.units
                .iter()
                .filter_map(|&id| state.units().get(id))
                .filter(|u| u.hp > 0 && rules.unit(u.kind).is_combat())
                .take(count)
                .count()
                == count
        }),
        ReceivesCityStateBonus(kind) => match ctx.prior_city_state_bonus {
            Some((minor, enabled)) if minor == *kind => enabled,
            _ => state.has_city_state_bonus(ctx.player, *kind),
        },
        PlayerEraAtLeast(era) => player().is_some_and(|p| p.era >= *era),
        AtPeaceWithAllMajors => !state.players().iter().any(|(id, p)| {
            p.alive
                && p.kind == crate::state::PlayerKind::Major
                && id != ctx.player
                && state.is_at_war(ctx.player, id)
        }),
        HomeContinent => player()
            .and_then(|p| state.cities().get(p.capital))
            .zip(
                combat
                    .map(|f| f.defender_plot)
                    .or(plot)
                    .or_else(|| city().map(|c| c.plot)),
            )
            .is_some_and(|(c, p)| state.board().continent(p) == state.board().continent(c.plot)),
        DifferentReligion => {
            let religion = |id| {
                state.players().get(id).and_then(|p| {
                    p.religion
                        .or_else(|| crate::progression::culture::majority_religion(state, p))
                })
            };
            combat
                .and_then(|c| c.opponent_owner)
                .and_then(religion)
                .zip(religion(ctx.player))
                .is_some_and(|(a, b)| a != b)
        }
        GpClass(k) => ctx.great_person == Some(*k),
        MilitaryAdvisory(support) => state.congress().resolutions.iter().any(|r| {
            r.support == *support
                && matches!(r.target,crate::state::congress::Target::Units(class)
                if ctx.unit.target.is_some_and(|k| rules.unit(k).promotion_class == class))
        }),
        Patronage(support) => crate::diplomacy::congress::major_effects(state, ctx.player)
            .is_some_and(|c| {
                c.resolutions.iter().any(|r| {
                    r.support == *support
                        && matches!(r.target,crate::state::congress::Target::GreatPeople(class)
                if ctx.great_person == Some(class))
                })
            }),
        MilitaryAllianceProduction => ctx.unit.target.is_some_and(|kind| {
            rules.unit(kind).formation != c6_rules::FormationClass::Civilian
                && state
                    .ally_at_level(ctx.player, c6_rules::Alliance::Military, 2)
                    .is_some_and(|ally| {
                        state.players().iter().any(|(other, p)| {
                            p.alive
                                && p.kind == crate::state::PlayerKind::Major
                                && (state.is_at_war(ctx.player, other)
                                    || state.is_at_war(ally, other))
                        })
                    })
        }),
        SharedResearch => state
            .ally_at_level(ctx.player, c6_rules::Alliance::Research, 3)
            .and_then(|id| state.players().get(id))
            .zip(player())
            .is_some_and(|(ally, p)| {
                p.current_tech == ally.current_tech
                    || p.current_tech.is_some_and(|tech| ally.has_tech(tech))
                    || ally.current_tech.is_some_and(|tech| p.has_tech(tech))
            }),
        CommonMilitaryEnemy => ctx.foreign_player.is_some_and(|enemy| {
            state
                .players()
                .get(enemy)
                .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
                && state.is_at_war(ctx.player, enemy)
                && state.living_allies(ctx.player).any(|(other, kind)| {
                    kind == c6_rules::Alliance::Military && state.is_at_war(other, enemy)
                })
        }),
        Age(age) => player().is_some_and(|p| p.ages.age == *age),
        RecentCityCapture(duration) => player()
            .and_then(|p| p.city_captured_turn)
            .is_some_and(|turn| turn > 0 && state.turn().saturating_sub(turn) <= *duration),
        RecentLiberationWar | RecentTerritorialWar | RecentSurpriseWar | RecentWarReceived
        | RecentCityLiberation => player()
            .and_then(|p| match pred {
                RecentLiberationWar => p.liberation_war_turn,
                RecentTerritorialWar => p.territorial_war_turn,
                RecentSurpriseWar => p.surprise_war_turn,
                RecentWarReceived => p.war_received_turn,
                _ => p.city_liberated_turn,
            })
            .is_some_and(|turn| turn > 0 && state.turn().saturating_sub(turn) <= 10),
        GoldenDedication(d) => player()
            .is_some_and(|p| p.ages.age.is_golden() && p.ages.dedications.contains(*d as usize)),
        HasCapital => player().is_some_and(|p| p.capital.is_some()),
        AtWar => !state.diplomacy().war_mask(ctx.player).is_empty(),
        // HasGovernmentTierBuilding checks possession, not operability.
        HasGovernmentBuildingTier(tier) => city().is_some_and(|c| {
            c.buildings
                .iter_ones()
                .any(|i| rules.buildings[i].government_tier == *tier)
        }),
        HasTech(tech) => player().is_some_and(|p| p.has_tech(*tech)),
        HasCivic(civic) => player().is_some_and(|p| p.has_civic(*civic)),
        // PlayerIsSuzerainOfX checks the actual envoy leader, independently
        // of economic alliance sharing for a minor's regular bonus.
        SuzerainOf(city) => state.players().iter().any(|(id, p)| {
            p.alive
                && p.kind == crate::state::PlayerKind::CityState
                && p.city_state == Some(*city)
                && state.suzerain(id) == Some(ctx.player)
        }),

        // Cities
        Work(kind) => ctx.city.work == Some(*kind),
        CityIndustry(effect) => resources::industry(rules, state, ctx, *effect, false),
        CityCorporation(effect) => resources::industry(rules, state, ctx, Some(*effect), true),
        CityProduct(product) => city().is_some_and(|c| {
            c.owner == ctx.player
                && c.works
                    .iter()
                    .any(|w| matches!(w.kind, c6_rules::WorkKind::Product(k, _) if k == *product))
        }),
        OwnedFeatureWithinThree(feature) => city().is_some_and(|c| {
            let b = state.board();
            b.geometry()
                .city_plots(c.plot)
                .any(|p| b.owner(p) == Some(c.owner) && b.feature(p) == *feature)
        }),
        HasWorldWonder => ctx.city.id.is_some_and(|city| {
            rules
                .wonders
                .iter()
                .any(|d| state.wonder_city(d.kind) == Some(city))
        }),
        HasNationalPark => ctx
            .city
            .id
            .is_some_and(|city| crate::progression::parks::has_tourism(rules, state, city)),
        DistrictNearShallowWater(kind) => city().is_some_and(|city| {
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
        FounderWorshipBuilding => city().is_some_and(|c| {
            c.majority_religion()
                .and_then(|id| state.religions().get(id))
                .filter(|r| r.founder == c.owner)
                .and_then(|r| r.worship)
                .and_then(|id| rules.belief(id).worship_building)
                .is_some_and(|b| c.has_building(b))
        }),
        HasWorshipBuilding => city().is_some_and(|c| {
            c.buildings
                .iter_ones()
                .any(|i| rules.buildings[i].worship && !c.pillaged_buildings.contains(i))
        }),
        FoundedByAnotherPlayer => city().is_some_and(|c| c.original_owner != c.owner),
        FoundedCoastalHomeContinent => city().is_some_and(|c| {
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
        ForeignContinentCity => city().is_some_and(|c| {
            state.players().get(c.owner).is_some_and(|p| {
                state.cities().get(p.capital).is_some()
                    && p.home_continent
                        .is_some_and(|home| home != state.board().continent(c.plot))
            })
        }),
        CityTerrainCount(..) | CityCapitalDistance(..) | UnitNearCapital(_) => {
            plots::location(state, ctx, pred)
        }
        CityOnCoast => city().is_some_and(|c| state.board().is_coastal_land(c.plot)),
        HappyCity => ctx
            .city
            .id
            .is_some_and(|id| crate::economy::city_net_amenities(rules, state, id) >= 3),
        EstablishedGovernor(g) => ctx.city.id.zip(player()).is_some_and(|(city, p)| {
            p.governor_assignments[*g as usize] == city && p.is_established(*g)
        }),
        // Local Informants attaches to the assigned city, including a
        // foreign host. SubjectStackLimit=1 even with several visitors.
        EstablishedPromotion(title @ c6_rules::GovernorPromotion::LocalInformants) => {
            ctx.city.id.is_some_and(|city| {
                state
                    .players()
                    .iter()
                    .any(|(_, p)| p.alive && p.has_established_promotion(city, *title))
            })
        }
        EstablishedPromotion(title) => ctx
            .city
            .id
            .zip(player())
            .is_some_and(|(city, p)| p.has_established_promotion(city, *title)),
        EstablishedTitles(n) => ctx.city.id.zip(player()).is_some_and(|(city, p)| {
            p.governor_at(city)
                .is_some_and(|g| p.is_established(g) && p.governor_title_count(g) >= *n)
        }),
        HasGovernor => ctx
            .city
            .id
            .is_some_and(|cid| crate::diplomacy::loyalty::city_has_governor(state, cid)),
        SpecialtyDistricts(n) => city().is_some_and(|c| {
            c.districts
                .iter()
                .filter_map(|&id| state.districts().get(id))
                .filter(|d| d.completed && !d.pillaged && rules.district(d.kind).specialty)
                .take(*n as usize)
                .count()
                == *n as usize
        }),
        PopulationAtLeast(n) => city().is_some_and(|c| c.population >= *n),
        AdjacencyAtLeast(n) => ctx.city.adjacency >= *n,
        HasGarrison => city().is_some_and(|c| {
            crate::economy::center_arrival(state, c).is_some()
                || crate::economy::garrisons(rules, state, c, None)
                    .next()
                    .is_some()
        }),
        ProducingBuildingIn(_)
        | ProducingWeaponProject
        | ProducingWalls
        | ProducingFloodBarrier
        | WonderEraAtMost(_)
        | ProducingDistrict(_)
        | ProducingDistrictType(_)
        | ProducingNearRiver
        | WonderEraBetween(_, _) => ctx.city.producing(rules, state, pred),
        CityPowered => {
            city().is_some_and(|c| crate::economy::power::fully_powered(rules, state, c))
        }
        // City Patron Goddess sets MustBeFunctioning=false on its inverse
        // requirement. Pillaging the first district cannot restore the bonus.
        NoSpecialtyDistrict => city().is_some_and(|c| {
            !c.districts
                .iter()
                .filter_map(|&id| state.districts().get(id))
                .any(|d| d.completed && rules.district(d.kind).specialty)
        }),
        RiverHolySite => city().is_some_and(|c| {
            c.districts
                .iter()
                .filter_map(|&id| state.districts().get(id))
                .any(|d| {
                    d.completed
                        && !d.pillaged
                        && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
                        && state.board().has_any_river(d.plot)
                })
        }),
        DistrictRole(role) => plot.is_some_and(|plot| {
            let kind = match ctx.city.production {
                Some(crate::state::ProductionItem::District { kind, plot: site }) if site == plot => {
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
        CityLoyalty { min, max } => city().is_some_and(|c| (*min..=*max).contains(&c.loyalty)),
        IsCapital => ctx
            .city
            .id
            .is_some_and(|cid| player().is_some_and(|p| p.capital == cid)),
        HasDistrict(kind) => city().is_some_and(|c| {
            c.districts.iter().any(|&did| {
                state.districts().get(did).is_some_and(|d| {
                    (d.kind == *kind || rules.district(d.kind).replaces == Some(*kind))
                        && d.completed
                        && !d.pillaged
                })
            })
        }),
        HasExactBuilding(kind) => city().is_some_and(|c| c.has_operating_building(*kind)),
        HasBuilding(kind) => city().is_some_and(|c| {
            c.has_operating_building(*kind)
                || rules
                    .leader(player().and_then(|p| p.leader))
                    .is_some_and(|l| c.has_operating_building(l.building(*kind)))
        }),

        // Plots
        OnOrAdjacentToCoast => plot
            .or_else(|| city().map(|c| c.plot))
            .is_some_and(|p| on_or_adjacent_to_coast(state, p)),
        VisibleResource => plot.is_some_and(|plot| {
            player().is_some_and(|player| {
                crate::visibility::live_resource_report(rules, state, player, plot).is_some()
            })
        }),
        NearbyFriendlyUnit(kind) => {
            plot.is_some_and(|p| {
                state.units().iter().any(|(_, u)| {
                    u.kind == *kind
                        && state.board().geometry().distance(p, u.plot) <= 1
                        && (u.owner == ctx.player
                            || state
                                .living_allies(ctx.player)
                                .any(|(ally, _)| ally == u.owner)
                            || (state.players().get(u.owner).is_some_and(|other| {
                                other.kind == crate::state::PlayerKind::CityState
                            }) && state.suzerain(u.owner) == Some(ctx.player)))
                })
            })
        }
        InWonderCity(k) => state.wonder_city(*k).is_some_and(|city| {
            ctx.city
                .id
                .or_else(|| plot.and_then(|p| state.board().city_owner(p)))
                == Some(city)
        }),
        NearWonder(k, range) => state
            .wonder_city(*k)
            .and_then(|city| state.cities().get(city))
            .zip(city())
            .is_some_and(|(host, c)| {
                host.territory.iter().any(|&p| {
                    state.board().wonder(p) == Some(*k)
                        && state.board().geometry().distance(p, c.plot) <= *range
                })
            }),
        AdjacentFeature(_) | AdjacentTerrain(_) | AdjacentNaturalWonder | AdjacentOwnedWonder => {
            plot.is_some_and(|plot| {
                let b = state.board();
                b.geometry()
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|n| match pred {
                        AdjacentFeature(f) => b.feature(n) == *f,
                        AdjacentTerrain(t) => b.terrain(n) == *t,
                        AdjacentNaturalWonder => b.natural_wonder(n).is_some(),
                        AdjacentOwnedWonder => {
                            // PlotAdjacentToWonder tests damage on the internal
                            // district, which survives pillage of the building.
                            b.owner(plot) == b.owner(n) && state.completed_wonder_at(n).is_some()
                        }
                        _ => unreachable!(),
                    })
            })
        }
        AppealAtLeast(n) => {
            plot.is_some_and(|p| crate::progression::parks::appeal(rules, state, p) >= *n)
        }
        AdjacentDistrict(kind) => plot.is_some_and(|plot| {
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
        NearHolySite(radius) => plot.is_some_and(|plot| {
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
        OnRiver => plot.is_some_and(|p| state.board().has_any_river(p)),
        FriendlyTerritory => ctx.plot.friendly_to(state, ctx.player),
        EnemyTerritory | AtWarWithPlotOwner => movement::enemy_territory(state, ctx, pred),
        // Site replacement checks the old type even when pillaged.
        ReplacingImprovement(kind) => {
            plot.and_then(|p| state.board().improvement(p)) == Some(*kind)
        }
        Improvement(kind) => plot.is_some_and(|plot| {
            state.board().improvement(plot) == Some(*kind)
                && !state.board().is_improvement_pillaged(plot)
        }),
        FreshWater => plot.is_some_and(|p| state.board().has_fresh_water(p)),
        PlotResource(kind) => plot.and_then(|p| state.board().resource(p)) == Some(*kind),
        ImprovedResource(class) => plot.is_some_and(|plot| {
            let b = state.board();
            b.improvement(plot).is_some()
                && !b.is_improvement_pillaged(plot)
                && b.resource(plot).is_some_and(|id| {
                    let res = rules.resource(id);
                    res.class == *class
                        && ((res.reveal_tech.is_none() && res.reveal_civic.is_none())
                            || player().is_some_and(|p| state.sees_resource(p, res)))
                })
        }),
        FollowsFoundedReligion | ForeignCityFollowingReligion => ctx
            // UnitNearReligiousCity follows the subject's position, including
            // a projected defender. CLASS_RELIGIOUS excludes Inquisitors.
            .plot
            .id
            .filter(|plot| {
                ctx.unit.target.is_some_and(|kind| {
                    let def = rules.unit(kind);
                    def.formation != c6_rules::FormationClass::Support
                        && (def.religious_strength == 0 || def.flags.requires_inquisition)
                }) && combat.is_some_and(|c| {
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
                (c.owner == ctx.player) == matches!(pred, FollowsFoundedReligion)
                    && c.majority_religion()
                        .is_some_and(|rid| player().is_some_and(|p| p.religion == Some(rid)))
            }),
        Terrain(t) => plot.is_some_and(|p| state.board().terrain(p) == *t),
        OldGrowthWoods => plot.is_some_and(|p| {
            state.board().feature(p) == c6_rules::Feature::Woods
                && !state.board().has_feature_been_added(p)
                && player()
                    .is_some_and(|player| crate::economy::actions::can_plant_woods(rules, player))
        }),
        PassableFeature => plot.is_some_and(|p| {
            let b = state.board();
            b.has_feature(p) && (b.is_passable_land(p) || b.is_navigable_water(p))
        }),
        Feature(f) => plot.is_some_and(|p| state.board().feature(p) == *f),
        Hills => plot.is_some_and(|p| state.board().is_hills(p)),

        // Units
        IndustryUnit(effect) => ctx.unit.target.is_some_and(|kind| {
            rules
                .industry
                .as_ref()
                .is_some_and(|mode| mode.unit_effects[kind.index()] == Some(*effect))
        }),
        InEscort => {
            unit().is_some_and(|u| u.escort.is_some() && !combat.is_some_and(|c| c.detached))
        }
        GuidedReligiousUnit => unit().is_some_and(|u| {
            crate::progression::religion::guru::guided_in(
                rules,
                state,
                u,
                plot.unwrap_or(u.plot),
                ctx.unit.aura_observer,
            )
        }),
        ReligiousUnit => unit().is_some_and(|u| rules.unit(u.kind).religious_strength > 0),
        UnitOnHomeContinent => unit().is_some_and(|unit| {
            state
                .players()
                .get(unit.owner)
                .and_then(|p| p.home_continent)
                == Some(state.board().continent(unit.plot))
        }),
        Levied => ctx
            .unit
            .id
            .is_some_and(|id| state.diplomacy().is_levied(id)),
        HasNotImproved => plot.is_some_and(|p| state.board().improvement(p).is_none()),
        UnitType(k) => ctx.unit.target.or_else(|| unit().map(|u| u.kind)) == Some(*k),
        Builder | Settler => ctx
            .unit
            .target
            .or_else(|| unit().map(|u| u.kind))
            .is_some_and(|kind| {
                let flags = rules.unit(kind).flags;
                if matches!(pred, Builder) {
                    flags.can_improve
                } else {
                    flags.can_found_city
                }
            }),
        UnitOnVegetation { owned } => movement::unit_ground(state, ctx) == Some((true, *owned)),
        SpreadsReligion => unit().is_some_and(|u| rules.unit(u.kind).flags.can_spread_religion),
        Formation(rank) => {
            unit().map(|u| u.formation).or(ctx.unit.delayed_formation) == Some(*rank)
        }
        // AdjustCityAllMilitaryUnitsProduction excludes only civilian
        // formations. Support units qualify even with zero combat strength.
        MilitaryUnit => ctx
            .unit
            .target
            .is_some_and(|k| rules.unit(k).formation != c6_rules::FormationClass::Civilian),
        Embarked => unit().is_some_and(|u| u.embarked),
        CombatUnit => definition().is_some_and(|u| u.is_combat()),
        UnitDomain(domain) => definition().is_some_and(|u| u.domain == *domain),
        AbilityTags(tags) => definition().is_some_and(|u| u.flags.ability_tags.matches(*tags)),
        CavalryAbilityClass => definition().is_some_and(|u| u.cavalry_ability_class()),
        UnitClass(class) => definition().is_some_and(|u| u.class == *class),
        PromotionClass(class) => definition().is_some_and(|u| u.promotion_class == *class),
        TrainingClass { class, first, last } => ctx.unit.target.is_some_and(|kind| {
            let d = rules.unit(kind);
            d.promotion_class == *class
                && (*first..=*last).contains(&d.training_era(state.start_era()))
        }),
        UnitEraAtMost(era) => {
            let kind = ctx.unit.kind(state);
            kind.is_some_and(|k| crate::combat::unit_era(state, ctx.player, rules.unit(k)) <= *era)
        }
        // PlotUnitFlanked tests different owners, including neutral combatants.
        UnitFlanked => plot.is_some_and(|plot| {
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

        // Combat
        OpponentAge(age) => combat
            .and_then(|f| f.opponent_owner)
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.ages.age == *age),
        OpponentMinor => combat
            .and_then(|f| f.opponent_owner)
            .and_then(|o| state.players().get(o))
            .is_some_and(|p| p.kind == PlayerKind::CityState),
        OpponentEraAtLeast(era) => combat
            .and_then(|c| c.opponent_era)
            .is_some_and(|e| e >= *era),
        CombatInFriendlyTerritory => combat.is_some_and(|c| {
            use crate::movement::borders::{Territory, territory_of};
            let owner = c.owner_at(state, c.defender_plot);
            territory_of(state, ctx.player, owner) == Territory::Friendly
        }),
        CombatNearOwned(radius) => combat.is_some_and(|c| {
            state
                .board()
                .geometry()
                .neighborhood(c.defender_plot, *radius)
                .any(|p| c.owner_at(state, p) == Some(ctx.player))
        }),
        CombatAttacking => combat.is_some_and(|c| c.attacking),
        CombatDefending => combat.is_some_and(|c| !c.attacking),
        CombatMethod(m) => combat.is_some_and(|c| c.method == Some(*m)),
        CombatVsAntiAir => combat.is_some_and(|c| c.opponent_anti_air),
        CombatVsUnitClass(cls) => combat.is_some_and(|c| c.opponent_class == Some(*cls)),
        CombatVsStrongerUnit => combat.is_some_and(|c| c.opponent_is_stronger),
        CombatVsCityOrDistrict => combat.is_some_and(|c| c.opponent_is_site),
        CombatVsDomain(d) => combat.is_some_and(|c| c.opponent_domain == Some(*d)),
        CombatVsFortified => combat.is_some_and(|c| c.opponent_fortified),
        CombatVsWounded => combat.is_some_and(|c| c.opponent_is_wounded),
        CombatOnRoughTerrain | CombatOnHills | CombatInWoods => {
            combat.is_some_and(|c| movement::combat_ground(state, *c, pred))
        }
        CombatOnDistrictOrCity | DefenderOnDistrict | DefenderOnDefensibleDistrict => {
            combat_district(rules, state, ctx, pred)
        }
        AttackerOnDefensiveImprovement => combat.is_some_and(|c| {
            let b = state.board();
            !b.is_improvement_pillaged(c.attacker_plot)
                && b.improvement(c.attacker_plot)
                    .is_some_and(|k| rules.improvement(k).defense_bonus >= 1)
        }),
        CombatVsBarbarian => combat.is_some_and(|c| c.opponent_is_barbarian),

        // Trade
        AlliedRoute
        | SuzerainRoute
        | CityStateRoute
        | DominantOverPlotOwner
        | InternationalRoute
        | Alliance(_) => {
            TradeContext::resolve(state, ctx).is_some_and(|trade| trade.matches(state, pred))
        }
        IncomingTradeBonus(level) => city().is_some_and(|c| c.incoming_trade_bonuses >= *level),
        CulturalAllianceRoute => ctx.city.id.is_some_and(|city| {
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
        TradingPostInTarget => ctx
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
    }
}

impl CombatEvalFacts {
    fn owner_at(&self, state: &GameState, plot: PlotId) -> Option<PlayerId> {
        if let Some(observer) = self.observer.and_then(|id| state.players().get(id)) {
            observer
                .discovered
                .contains(plot.index())
                .then(|| observer.remembered[plot.index()].owner())
                .flatten()
        } else {
            state.board().owner(plot)
        }
    }
}

struct TradeContext {
    player: PlayerId,
    partner: PlayerId,
}
impl TradeContext {
    fn resolve(state: &GameState, ctx: &EvalContext) -> Option<Self> {
        // A remembered quote supplies a partner without a live destination plot.
        let partner = ctx
            .plot
            .id
            .map_or(ctx.foreign_player, |p| state.board().owner(p))?;
        Some(Self {
            player: ctx.player,
            partner,
        })
    }
    fn matches(self, state: &GameState, pred: &Predicate) -> bool {
        let Self { player, partner } = self;
        if let Predicate::Alliance(kind) = pred {
            return state.diplomacy().get(player, partner).alliance_kind == Some(*kind);
        }
        player != partner
            && match pred {
                Predicate::InternationalRoute => true,
                Predicate::AlliedRoute => state.diplomacy().get(player, partner).alliance,
                Predicate::SuzerainRoute => {
                    state.suzerain(partner) == Some(player)
                        || state.suzerain(player) == Some(partner)
                }
                Predicate::CityStateRoute => state
                    .players()
                    .get(partner)
                    .is_some_and(|p| p.kind == PlayerKind::CityState),
                Predicate::DominantOverPlotOwner => state
                    .players()
                    .get(player)
                    .is_some_and(|p| p.tourism.dominant_over.contains(partner.index())),
                _ => false,
            }
    }
}

impl CityContext {
    fn producing(&self, rules: &CompiledRules, state: &GameState, pred: &Predicate) -> bool {
        use crate::state::ProductionItem as Item;
        self.production
            .or_else(|| {
                self.get(state)
                    .and_then(|c| c.active_order())
                    .map(|o| o.item)
            })
            .and_then(|order| match order {
                // Repairs use the same building and zoning multipliers.
                Item::RepairDistrict(id) => state.districts().get(id).map(|d| Item::District {
                    kind: d.kind,
                    plot: d.plot,
                }),
                Item::RepairBuilding(kind) => Some(Item::Building(kind)),
                item => Some(item),
            })
            .is_some_and(|item| match (pred, item) {
                (Predicate::ProducingDistrictType(expected), Item::District { kind, .. }) => {
                    kind == *expected
                }
                (Predicate::ProducingDistrict(role), Item::District { kind, .. }) => {
                    rules.district(kind).role == *role
                }
                (Predicate::ProducingNearRiver, Item::District { plot, .. }) => {
                    plot.is_some() && state.board().has_any_river(plot)
                }
                (Predicate::ProducingNearRiver, Item::Wonder { kind, plot }) => {
                    plot.is_some()
                        && !state.board().wonder_pillaged(kind)
                        && state.board().has_any_river(plot)
                }
                (Predicate::WonderEraBetween(a, b), Item::Wonder { kind, .. }) => {
                    (*a..=*b).contains(&rules.wonder(kind).era)
                }
                (Predicate::ProducingBuildingIn(role), Item::Building(k)) => {
                    rules.district(rules.building(k).district).role == *role
                }
                (Predicate::ProducingWeaponProject, Item::Project(k)) => {
                    rules.project(k).weapon.is_some()
                }
                (Predicate::ProducingFloodBarrier, Item::Building(k)) => {
                    rules.building(k).blocks_coastal_flooding
                }
                (Predicate::ProducingWalls, Item::Building(k)) => {
                    rules.building(k).outer_defense_hp > 0
                }
                (Predicate::WonderEraAtMost(era), Item::Wonder { kind, .. }) => {
                    rules.wonder(kind).era <= *era
                }
                _ => false,
            })
    }
}

fn combat_district(
    rules: &CompiledRules,
    state: &GameState,
    ctx: &EvalContext,
    pred: &Predicate,
) -> bool {
    let plot = if matches!(pred, Predicate::CombatOnDistrictOrCity) {
        ctx.plot.id
    } else {
        ctx.combat.map(|c| c.defender_plot)
    };
    // IsDefensible always accepts the city center. The separate
    // PlotHasAnyDistrict and PlotUnitCityHasAnyDistrict requirements
    // default MustBeFunctioning to true, even at a city center.
    let matches_district = |kind, active: bool, garrison: bool| {
        let def = rules.district(kind);
        if matches!(pred, Predicate::DefenderOnDefensibleDistrict) {
            def.role == c6_rules::DistrictRole::Center || active && def.defensible && garrison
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
                m.navigation & crate::state::RememberedPlot::DISTRICT_ACTIVE != 0,
                m.navigation & crate::state::RememberedPlot::NO_GARRISON == 0,
            );
    }
    plot.and_then(|p| state.board().district(p))
        .and_then(|id| state.districts().get(id))
        .is_some_and(|d| matches_district(d.kind, d.completed && !d.pillaged, d.max_hp > 0))
}
