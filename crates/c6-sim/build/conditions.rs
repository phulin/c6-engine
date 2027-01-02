use c6_rules::{Channel, CompiledModifier, Predicate, TargetKind};
pub fn condition(p: &Predicate) -> String {
    use Predicate::*;
    match p {
        Always => "true".into(),
        Not(inner) => format!("!({})", condition(inner)),
        All(ps) | Any(ps) => {
            let all = matches!(p, All(_));
            if ps.is_empty() {
                return all.to_string();
            }
            let terms = ps.iter().map(condition).collect::<Vec<_>>();
            format!("({})", terms.join(if all { " && " } else { " || " }))
        }
        CityStatePlayer => "self.city_state_player().unwrap_or(false)".into(),
        PlayerEraAtLeast(era) => {
            format!("self.player_era_at_least(c6_rules::Era::{era:?}).unwrap_or(false)")
        }
        Age(age) => format!("self.age(c6_rules::Age::{age:?}).unwrap_or(false)"),
        HasCapital => "self.has_capital().unwrap_or(false)".into(),
        AtWar => "!self.state.diplomacy().war_mask(self.owner()).is_empty()".into(),
        HasTech(tech) => format!("self.has_tech(c6_core::TechKind::{tech:?}).unwrap_or(false)"),
        HasCivic(civic) => {
            format!("self.has_civic(c6_core::CivicKind::{civic:?}).unwrap_or(false)")
        }
        CityOnCoast => "self.city_on_coast().unwrap_or(false)".into(),
        PopulationAtLeast(n) => format!("self.population_at_least({n}).unwrap_or(false)"),
        CityPowered => "self.city_powered().unwrap_or(false)".into(),
        CityLoyalty { min, max } => format!("self.city_loyalty({min},{max}).unwrap_or(false)"),
        HasExactBuilding(kind) => {
            format!("self.has_exact_building(c6_core::BuildingKind::{kind:?}).unwrap_or(false)")
        }
        HasBuilding(kind) => format!("self.has_building(c6_core::BuildingKind::{kind:?})"),
        EcstaticCity => "self.ecstatic_city().unwrap_or(false)".into(),
        HappyCity => "self.happy_city().unwrap_or(false)".into(),
        AdjacencyAtLeast(n) => format!("self.adjacency_at_least({n})"),
        IsCapital => "self.is_capital().unwrap_or(false)".into(),
        AdjacentTerrain(t) => {
            format!("self.adjacent_terrain(c6_rules::Terrain::{t:?}).unwrap_or(false)")
        }
        Terrain(t) => format!("self.terrain(c6_rules::Terrain::{t:?}).unwrap_or(false)"),
        Feature(f) => format!("self.feature(c6_rules::Feature::{f:?}).unwrap_or(false)"),
        Hills => "self.hills().unwrap_or(false)".into(),
        ReligiousUnit => "self.religious_unit()".into(),
        UnitType(k) => format!("self.unit_type(c6_core::UnitKind::{k:?})"),
        Builder => "self.builder().unwrap_or(false)".into(),
        Settler => "self.settler().unwrap_or(false)".into(),
        CombatUnit => "self.combat_unit().unwrap_or(false)".into(),
        UnitDomain(domain) => {
            format!("self.unit_domain(c6_rules::Domain::{domain:?}).unwrap_or(false)")
        }
        AbilityTags(tags) => format!(
            "self.ability_tags(c6_rules::AbilityTags::from_bits({})).unwrap_or(false)",
            tags.bits()
        ),
        CavalryAbilityClass => "self.cavalry_ability_class().unwrap_or(false)".into(),
        UnitClass(class) => {
            format!("self.unit_class(c6_rules::UnitClass::{class:?}).unwrap_or(false)")
        }
        PromotionClass(class) => {
            format!("self.promotion_class(c6_rules::UnitClass::{class:?}).unwrap_or(false)")
        }
        SpreadsReligion => {
            "self.unit.is_some_and(|u| self.state.rules().unit(u.kind).flags.can_spread_religion)"
                .into()
        }
        CombatAttacking => "self.combat_attacking().unwrap_or(false)".into(),
        CombatDefending => "self.combat_defending().unwrap_or(false)".into(),
        CombatMethod(m) => {
            format!("self.combat_method(c6_rules::AttackMode::{m:?}).unwrap_or(false)")
        }
        CombatVsAntiAir => "self.combat_vs_anti_air().unwrap_or(false)".into(),
        CombatVsUnitClass(cls) => {
            format!("self.combat_vs_unit_class(c6_rules::UnitClass::{cls:?}).unwrap_or(false)")
        }
        MajorHandicap { human, min, max } => format!(
            "self.major_handicap({human},c6_rules::Difficulty::{min:?},c6_rules::Difficulty::{max:?})"
        ),
        CityStateOfCategory(category) => {
            format!("self.city_state_of_category(c6_rules::CityStateCategory::{category:?})")
        }
        CombatUnitsAtLeast(n) => format!("self.combat_units_at_least({n})"),
        AtPeaceWithAllMajors => "self.at_peace_with_all_majors()".into(),
        HomeContinent => "self.home_continent()".into(),
        DifferentReligion => "self.different_religion().unwrap_or(false)".into(),
        GpClass(k) => format!("self.gp_class(c6_rules::GreatPersonClass::{k:?})"),
        MilitaryAdvisory(support) => format!("self.military_advisory({support})"),
        Patronage(support) => format!("self.patronage({support})"),
        MilitaryAllianceProduction => "self.military_alliance_production()".into(),
        SharedResearch => "self.shared_research()".into(),
        CommonMilitaryEnemy => "self.common_military_enemy().unwrap_or(false)".into(),
        RecentCityCapture(duration) => {
            format!("self.recent_city_capture({duration}).unwrap_or(false)")
        }
        RecentLiberationWar => "self.recent_liberation_war().unwrap_or(false)".into(),
        RecentTerritorialWar => "self.recent_territorial_war().unwrap_or(false)".into(),
        RecentSurpriseWar => "self.recent_surprise_war().unwrap_or(false)".into(),
        RecentWarReceived => "self.recent_war_received().unwrap_or(false)".into(),
        RecentCityLiberation => "self.recent_city_liberation().unwrap_or(false)".into(),
        GoldenDedication(d) => format!("self.golden_dedication(c6_rules::Dedication::{d:?})"),
        SuzerainOf(city) => format!("self.suzerain_of(c6_rules::CityState::{city:?})"),
        CityIndustry(effect) => format!(
            "self.city_industry({})",
            effect.map_or_else(
                || "None".to_owned(),
                |e| format!("Some(c6_rules::IndustryEffect::{e:?})")
            )
        ),
        CityCorporation(effect) => {
            format!("self.city_corporation(c6_rules::IndustryEffect::{effect:?})")
        }
        HasGovernmentBuildingTier(tier) => {
            format!("self.has_government_building_tier({tier}).unwrap_or(false)")
        }
        CityProduct(product) => {
            format!("self.city_product(c6_rules::works::Product::{product:?}).unwrap_or(false)")
        }
        OwnedFeatureWithinThree(feature) => format!(
            "self.owned_feature_within_three(c6_rules::Feature::{feature:?}).unwrap_or(false)"
        ),
        DistrictNearShallowWater(kind) => format!(
            "self.district_near_shallow_water(c6_core::DistrictKind::{kind:?}).unwrap_or(false)"
        ),
        FounderWorshipBuilding => "self.founder_worship_building().unwrap_or(false)".into(),
        HasWorshipBuilding => "self.has_worship_building().unwrap_or(false)".into(),
        FoundedByAnotherPlayer => "self.founded_by_another_player().unwrap_or(false)".into(),
        TrajanMonumentCulture => "self.city.is_some_and(|c| c.trajan_monument && (c.initial_monument_culture || c.loyalty == 100))".into(),
        TrajanMonument => "self.city.is_some_and(|c| c.trajan_monument)".into(),
        FoundedCoastalHomeContinent => {
            "self.founded_coastal_home_continent().unwrap_or(false)".into()
        }
        ForeignContinentCity => "self.foreign_continent_city().unwrap_or(false)".into(),
        SpecialtyDistricts(n) => format!("self.specialty_districts({n}).unwrap_or(false)"),
        HasGarrison => "self.has_garrison().unwrap_or(false)".into(),
        NoSpecialtyDistrict => "self.no_specialty_district().unwrap_or(false)".into(),
        RiverHolySite => "self.river_holy_site().unwrap_or(false)".into(),
        HasDistrict(kind) => format!("self.has_district(c6_core::DistrictKind::{kind:?})"),
        HasWorldWonder => "self.has_world_wonder().unwrap_or(false)".into(),
        HasNationalPark => "self.has_national_park().unwrap_or(false)".into(),
        FestivalLuxury => "self.festival_luxury().unwrap_or(false)".into(),
        AdjacentImprovement(kind) => format!(
            "self.adjacent_improvement(c6_core::ImprovementKind::{kind:?}).unwrap_or(false)"
        ),
        DivineWind => "self.divine_wind().unwrap_or(false)".into(),
        EstablishedTitles(n) => format!("self.established_titles({n}).unwrap_or(false)"),
        HasGovernor => "self.has_governor().unwrap_or(false)".into(),
        ProducingDistrictType(expected) => format!(
            "self.producing_district_type(c6_core::DistrictKind::{expected:?}).unwrap_or(false)"
        ),
        ProducingDistrict(role) => {
            format!("self.producing_district(c6_rules::DistrictRole::{role:?}).unwrap_or(false)")
        }
        ProducingNearRiver => "self.producing_near_river().unwrap_or(false)".into(),
        WonderEraBetween(first, last) => format!(
            "self.wonder_era_between(c6_rules::Era::{first:?},c6_rules::Era::{last:?}).unwrap_or(false)"
        ),
        WonderEraAtMost(era) => {
            format!("self.wonder_era_at_most(c6_rules::Era::{era:?}).unwrap_or(false)")
        }
        ProducingBuilding(kind) => {
            format!("self.producing_building(c6_core::BuildingKind::{kind:?}).unwrap_or(false)")
        }
        ProducingBuildingIn(role) => {
            format!("self.producing_building_in(c6_rules::DistrictRole::{role:?}).unwrap_or(false)")
        }
        ProducingWeaponProject => "self.producing_weapon_project().unwrap_or(false)".into(),
        ProducingFloodBarrier => "self.producing_flood_barrier().unwrap_or(false)".into(),
        ProducingWalls => "self.producing_walls().unwrap_or(false)".into(),
        DistrictRole(role) => format!("self.district_role(c6_rules::DistrictRole::{role:?})"),
        OnOrAdjacentToCoast => "self.on_or_adjacent_to_coast()".into(),
        VisibleResource => "self.visible_resource().unwrap_or(false)".into(),
        NearbyFriendlyUnit(k) => {
            format!("self.nearby_friendly_unit(c6_core::UnitKind::{k:?}).unwrap_or(false)")
        }
        AdjacentFriendlyHoplite => "self.adjacent_friendly_hoplite().unwrap_or(false)".into(),
        NearFriendlyReligiousUnit => "self.near_friendly_religious_unit().unwrap_or(false)".into(),
        CombatNearFriendlyTerritory(radius) => {
            format!("self.combat_near_friendly_territory({radius}).unwrap_or(false)")
        }
        CombatOnOcean => "self.combat_on_ocean().unwrap_or(false)".into(),
        NearPark => "self.near_park(false).unwrap_or(false)".into(),
        NearOwnedPark => "self.near_park(true).unwrap_or(false)".into(),
        AdjacentFeature(f) => {
            format!("self.adjacent_feature(c6_rules::Feature::{f:?}).unwrap_or(false)")
        }
        AdjacentNaturalWonder => "self.adjacent_natural_wonder().unwrap_or(false)".into(),
        AdjacentOwnedWonder => "self.adjacent_owned_wonder().unwrap_or(false)".into(),
        AppealAtLeast(n) => format!("self.appeal_at_least({n}).unwrap_or(false)"),
        AdjacentDistrict(kind) => {
            format!("self.adjacent_district(c6_core::DistrictKind::{kind:?}).unwrap_or(false)")
        }
        NearHolySite(radius) => format!("self.near_holy_site({radius}).unwrap_or(false)"),
        OnRiver => "self.on_river().unwrap_or(false)".into(),
        ReplacingImprovement(kind) => format!(
            "self.replacing_improvement(c6_core::ImprovementKind::{kind:?}).unwrap_or(false)"
        ),
        Improvement(kind) => {
            format!("self.improvement(c6_core::ImprovementKind::{kind:?}).unwrap_or(false)")
        }
        FreshWater => "self.fresh_water().unwrap_or(false)".into(),
        PlotResource(kind) => {
            format!("self.plot_resource(c6_core::ResourceKind::{kind:?}).unwrap_or(false)")
        }
        ImprovedResource(class) => {
            format!("self.improved_resource(c6_rules::ResourceClass::{class:?}).unwrap_or(false)")
        }
        OldGrowthWoods => "self.old_growth_woods().unwrap_or(false)".into(),
        PassableFeature => "self.passable_feature().unwrap_or(false)".into(),
        HasNotImproved => "self.has_not_improved().unwrap_or(false)".into(),
        UnitFlanked => "self.unit_flanked().unwrap_or(false)".into(),
        InWonderCity(k) => format!("self.in_wonder_city(c6_core::WonderKind::{k:?})"),
        NearWonder(k, range) => format!("self.near_wonder(c6_core::WonderKind::{k:?},{range})"),
        NearCoast => "self.near_coast()".into(),
        FriendlyTerritory => "self.friendly_territory()".into(),
        EnemyTerritory => "self.enemy_territory()".into(),
        AtWarWithPlotOwner => "self.at_war_with_plot_owner()".into(),
        FollowsFoundedReligion => "self.follows_founded_religion().unwrap_or(false)".into(),
        ForeignCityFollowingReligion => {
            "self.foreign_city_following_religion().unwrap_or(false)".into()
        }
        IndustryUnit(effect) => format!("self.industry_unit(c6_rules::IndustryEffect::{effect:?})"),
        InEscort => "self.in_escort()".into(),
        GuidedReligiousUnit => "self.guided_religious_unit()".into(),
        ReligiousShoreGrant => "self.religious_shore_grant()".into(),
        Levied => "self.levied()".into(),
        UnitEraAtMost(era) => {
            format!("self.unit_era_at_most(c6_rules::Era::{era:?}).unwrap_or(false)")
        }
        UnitOnVegetation { owned } => format!("self.unit_on_vegetation({owned})"),
        Formation(rank) => format!("self.formation(c6_rules::MilitaryFormation::{rank:?})"),
        MilitaryUnit => "self.military_unit()".into(),
        Embarked => "self.embarked()".into(),
        TrainingClass { class, first, last } => format!(
            "self.training_class(c6_rules::UnitClass::{class:?},c6_rules::Era::{first:?},c6_rules::Era::{last:?})"
        ),
        OpponentFreeCities => "self.opponent_free_cities().unwrap_or(false)".into(),
        OpponentAge(age) => format!("self.opponent_age(c6_rules::Age::{age:?}).unwrap_or(false)"),
        OpponentMinor => "self.opponent_minor().unwrap_or(false)".into(),
        OpponentEraAtLeast(era) => {
            format!("self.opponent_era_at_least(c6_rules::Era::{era:?}).unwrap_or(false)")
        }
        CombatOutsideOwnTerritory => "self.combat_outside_own_territory().unwrap_or(false)".into(),
        CombatInFriendlyTerritory => "self.combat_in_friendly_territory().unwrap_or(false)".into(),
        CombatInOrUnitAdjacentToOwned => {
            "self.combat_in_or_unit_adjacent_to_owned().unwrap_or(false)".into()
        }
        CombatVsStrongerUnit => "self.combat_vs_stronger_unit().unwrap_or(false)".into(),
        CombatVsCityOrDistrict => "self.combat_vs_city_or_district().unwrap_or(false)".into(),
        CombatVsDomain(d) => {
            format!("self.combat_vs_domain(c6_rules::Domain::{d:?}).unwrap_or(false)")
        }
        CombatVsFortified => "self.combat_vs_fortified().unwrap_or(false)".into(),
        CombatVsWounded => "self.combat_vs_wounded().unwrap_or(false)".into(),
        CombatOnHills => "self.combat_on_hills().unwrap_or(false)".into(),
        CombatInWoods => "self.combat_in_woods().unwrap_or(false)".into(),
        CombatOnRoughTerrain => "self.combat_on_rough_terrain().unwrap_or(false)".into(),
        AttackerOnDefensiveImprovement => {
            "self.attacker_on_defensive_improvement().unwrap_or(false)".into()
        }
        CombatVsBarbarian => "self.combat_vs_barbarian().unwrap_or(false)".into(),
        CombatOnDistrictOrCity => "self.combat_on_district_or_city().unwrap_or(false)".into(),
        DefenderOnDistrict => "self.defender_on_district().unwrap_or(false)".into(),
        DefenderOnDefensibleDistrict => {
            "self.defender_on_defensible_district().unwrap_or(false)".into()
        }
        InternationalRoute => "self.international_route()".into(),
        AlliedRoute => "self.allied_route().unwrap_or(false)".into(),
        SuzerainRoute => "self.suzerain_route().unwrap_or(false)".into(),
        CityStateRoute => "self.city_state_route().unwrap_or(false)".into(),
        DominantOverPlotOwner => "self.dominant_over_plot_owner().unwrap_or(false)".into(),
        TradingPostInTarget => "self.trading_post_in_target()".into(),
        CityCapitalDistance(min, max) => format!("self.city_capital_distance({min},{max})"),
        CityTerrainCount(t, amount) => {
            format!("self.city_terrain_count(c6_rules::Terrain::{t:?},{amount})")
        }
        UnitNearCapital(range) => format!("self.unit_near_capital({range})"),
        ReceivesCityStateBonus(kind) => {
            format!("self.receives_city_state_bonus(c6_rules::CityState::{kind:?})")
        }
        EstablishedGovernor(g) => {
            format!("self.established_governor(c6_rules::GovernorKind::{g:?}).unwrap_or(false)")
        }
        EstablishedPromotion(title) => format!(
            "self.established_promotion(c6_rules::GovernorPromotion::{title:?}).unwrap_or(false)"
        ),
        Retired(k) => {
            format!("self.retired(c6_rules::great_people::actions::Legacy::{k:?}).unwrap_or(false)")
        }
    }
}

// Only invariant prerequisites may suppress a row on installation. In
// particular, the inland exceptions depend on the plot supplied at query time.
pub fn gate(m: &CompiledModifier) -> String {
    use Predicate::*;
    use TargetKind::*;
    let d = &m.def;
    let city = d.target == City;
    let require = || super::requirements(m);
    if city && super::fixed_source(m) {
        return require();
    }
    match &d.predicate {
        All(parts) if matches!(d.target, City | Plot | Player) => {
            let mut terms = Vec::new();
            for p in parts {
                let check = match p {
                    GoldenDedication(_) => condition(p),
                    InWonderCity(_) if city || d.target == Plot => condition(p),
                    ReceivesCityStateBonus(k)
                        if *k == c6_rules::CityState::Auckland
                            || city && *k == c6_rules::CityState::NanMadol =>
                    {
                        format!(
                            "self.state.has_city_state_bonus(self.owner(),c6_rules::CityState::{k:?})"
                        )
                    }
                    CityStatePlayer | CityStateOfCategory(_) if city => condition(&CityStatePlayer),
                    HasBuilding(_)
                    | HasTech(_)
                    | Retired(_)
                    | EstablishedPromotion(_)
                    | ReceivesCityStateBonus(_)
                        if city && super::settled(p) =>
                    {
                        condition(p)
                    }
                    _ => continue,
                };
                terms.push(check);
            }
            if !terms.is_empty() {
                return terms.join(" && ");
            }
        }
        MajorHandicap { .. } if city => {
            return "self.player.is_some_and(|p|p.kind == PlayerKind::Major)".into();
        }
        EstablishedPromotion(_) if city && d.channel == Channel::GrowthPercent => return require(),
        InWonderCity(_) | Retired(_) | HasCivic(_) if city && d.channel == Channel::TourismFlat => {
            return require();
        }
        _ => {}
    }
    "true".into()
}
