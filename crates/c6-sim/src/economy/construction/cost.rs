//! Production, purchase eligibility and currency-specific costs.
use super::*;
use c6_state::congress::UnitCost;
/// Production cost in hundredths for `item` for `player_id`.
pub fn production_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    item: ProductionItem,
) -> i32 {
    let player = state.players().get(player_id);
    match item {
        ProductionItem::RepairDistrict(id) => state.districts().get(id).map_or(0, |d| {
            let cost = super::super::district_cost::price(rules, state, player_id, d.kind, d.plot);
            super::super::district_cost::repair(cost)
        }),
        ProductionItem::RepairBuilding(kind) => {
            super::super::district_cost::repair(rules.building(kind).cost.max(1))
        }
        ProductionItem::Unit(kind) => {
            let def = rules.unit(kind);
            let built = player.map_or(0, |p| p.unit_built_count(kind)) as i32;
            let cost = if let Some(percent) = def.progress_target_percent {
                let progress =
                    super::super::actions::progress_percent(rules, state, player_id) as i32;
                super::super::production::scaled_value(def.cost, percent, progress)
            } else {
                def.cost + def.cost_progression * built
            };
            super::super::congress::price(state, def, UnitCost::Production, i64::from(cost.max(1)))
                as i32
                * 100
        }
        ProductionItem::Building(kind) => rules.building(kind).cost.max(1) * 100,
        ProductionItem::District { kind, plot } => {
            super::super::district_cost::price(rules, state, player_id, kind, plot) * 100
        }
        ProductionItem::Wonder { kind, .. } => rules.wonder(kind).cost.max(1) * 100,
        ProductionItem::Project(kind) => {
            let def = rules.project(kind);
            let base = def.cost;
            let cost = if let Some(percent) = def.progress_target_percent {
                let progress =
                    super::super::actions::progress_percent(rules, state, player_id) as i32;
                super::super::production::scaled_value(base, percent, progress)
            } else {
                base
            };
            cost.max(1) * 100
        }
    }
}

/// Use the owning city for variable building costs, including flood barriers.
pub fn city_production_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city: &c6_state::City,
    item: ProductionItem,
) -> i32 {
    if let ProductionItem::Project(k) = item
        && rules.project(k).repair_outer_defenses
    {
        return super::super::defenses::cost(state, city);
    }
    let base = production_cost_hundredths(rules, state, city.owner, item);
    if let ProductionItem::Building(k) = item
        && rules.building(k).blocks_coastal_flooding
    {
        return base * crate::climate::coast::multiplier(state, city);
    }
    base
}

/// The barracks and stable requirement is a single OR, regardless of
/// how many copies of these buildings or their replacements are present.
pub(crate) fn military_tiers(r: &CompiledRules, c: &c6_state::City) -> i32 {
    use c6_rules::EncampmentBuilding::*;
    let mut bits = 0u8;
    for i in c.buildings.iter_ones() {
        let b = &r.buildings[i];
        if c.has_operating_building(b.kind) {
            bits |= match b.encampment_building {
                Some(Barracks | Stable) => 1,
                Some(Armory) => 2,
                Some(MilitaryAcademy) => 4,
                None => 0,
            };
        }
    }
    bits.count_ones() as i32
}

fn military_discount(r: &CompiledRules, s: &GameState, c: &c6_state::City, k: UnitKind) -> i32 {
    let u = r.unit(k);
    if u.domain != Domain::Land
        || u.formation == c6_rules::FormationClass::Civilian
        || !s.has_city_state_bonus(c.owner, c6_rules::CityState::Ngazargamu)
    {
        return 0;
    }
    20 * military_tiers(r, c)
}

/// Gold purchase cost in hundredths (`4x` production cost, discounted by modifiers).
pub fn gold_purchase_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
) -> Option<i64> {
    match item {
        ProductionItem::Unit(k)
            if rules
                .units
                .get(k.index())
                .is_none_or(|d| d.flags.spy || d.flags.faith_purchase) =>
        {
            None
        }
        ProductionItem::Building(k)
            if rules.buildings.get(k.index())?.blocks_coastal_flooding
                || rules.building(k).outer_defense_hp > 0 =>
        {
            None
        }
        ProductionItem::Unit(_) | ProductionItem::Building(_) => {
            let city = state.cities().get(city_id)?;
            let owner = city.owner;
            if !stockpile::can_purchase(rules, state, state.players().get(owner)?, city_id, item) {
                return None;
            }
            if let ProductionItem::Building(b) = item
                && super::super::congress::banned(rules, state, owner, b)
            {
                return None;
            }
            let prod = i64::from(production_cost_hundredths(rules, state, owner, item));
            let mut ctx = EvalContext::for_city(owner, city_id);
            let unit_discount = if let ProductionItem::Unit(k) = item {
                ctx.target_unit_kind = Some(k);
                modifiers::sum_i32(
                    rules,
                    state,
                    TargetKind::City,
                    Channel::UnitPurchaseDiscount,
                    &ctx,
                ) + military_discount(rules, state, city, k)
            } else {
                0
            };
            let disc = modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::PurchaseDiscountPercent,
                &ctx,
            )
            .saturating_add(unit_discount) as i64;
            let gold = (prod * 4 * (100 - disc) / 10000).max(1);
            let gold = if let ProductionItem::Unit(k) = item {
                super::super::congress::price(state, rules.unit(k), UnitCost::Gold, gold)
            } else {
                gold
            };
            Some((gold - gold % 5) * 100)
        }
        _ => None,
    }
}

/// Faith purchase validation & cost for religious units (Missionary, Apostle).
pub fn faith_purchase_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    unit_kind: UnitKind,
) -> Result<i64, &'static str> {
    let city = state.cities().get(city_id).ok_or("unknown city")?;
    let def = rules
        .units
        .get(unit_kind.index())
        .ok_or("unknown faith unit")?;
    let p = state.players().get(city.owner).ok_or("unknown player")?;
    if def.prereq_tech.is_some_and(|t| !p.has_tech(t))
        || def.prereq_civic.is_some_and(|c| !p.has_civic(c))
        || match def.city_state_unlock {
            Some(city_state) => !state.has_city_state_bonus(city.owner, city_state),
            None => def.flags.unique && !p.unique_units.contains(unit_kind.index()),
        }
    {
        return Err("missing faith purchase prerequisite");
    }
    if def.flags.requires_inquisition && !p.launched_inquisition {
        return Err("requires an inquisition");
    }
    if let Some(required) = def.prereq_building
        && !city.buildings.iter_ones().any(|i| {
            !city.pillaged_buildings.contains(i)
                && (rules.buildings[i].kind == required
                    || rules.buildings[i].replaces == Some(required))
        })
    {
        return Err("missing unit prerequisite building");
    }
    if def.promotion_class == c6_rules::UnitClass::Monk {
        let mut ctx = EvalContext::for_city(city.owner, city_id);
        ctx.target_unit_kind = Some(unit_kind);
        if !modifiers::has_flag(rules, state, c6_rules::RuleFlag::FaithUnit, &ctx) {
            return Err("monastery requires Warrior Monks and a Temple");
        }
    }
    if !stockpile::can_purchase(rules, state, p, city_id, ProductionItem::Unit(unit_kind)) {
        return Err("insufficient strategic resource");
    }
    if def.faith_cost <= 0 {
        let mut ctx = EvalContext::for_city(city.owner, city_id);
        ctx.target_unit_kind = Some(unit_kind);
        if !modifiers::has_flag(rules, state, c6_rules::RuleFlag::FaithUnit, &ctx) {
            return Err("unit cannot be purchased with faith");
        }
        can_produce(rules, state, city_id, ProductionItem::Unit(unit_kind))?;
    }
    if def.religious_strength > 0 {
        let has_holy_site = city.districts.iter().any(|&did| {
            state.districts().get(did).is_some_and(|d| {
                d.completed
                    && !d.pillaged
                    && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
            })
        });
        if !has_holy_site {
            return Err("requires completed Holy Site");
        }
        if city.majority_religion().is_none() {
            return Err("city has no majority religion");
        }
    }
    let discount = if def.religious_strength > 0 {
        modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::FaithPurchaseDiscount,
            &EvalContext::for_city(city.owner, city_id),
        )
        .clamp(0, 100)
    } else {
        0
    };
    let mut ctx = EvalContext::for_city(city.owner, city_id);
    ctx.target_unit_kind = Some(unit_kind);
    let discount = discount
        + military_discount(rules, state, city, unit_kind)
        + if def.promotion_class == c6_rules::UnitClass::RockBand {
            i32::from(p.competition_rewards.band_discount)
        } else {
            0
        };
    let discount = discount
        + modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::UnitPurchaseDiscount,
            &ctx,
        );
    let production = i64::from(production_cost_hundredths(
        rules,
        state,
        city.owner,
        ProductionItem::Unit(unit_kind),
    )) / 100;
    let faith = (2 * production * i64::from(100 - discount) / 100).max(1);
    let faith = super::super::congress::price(state, def, UnitCost::Faith, faith);
    Ok((faith - faith % 5) * 100)
}
