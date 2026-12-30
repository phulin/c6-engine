//! Production, purchase eligibility and currency-specific costs.
use super::*;
use crate::state::congress::UnitCost;
use c6_rules::MilitaryFormation;
fn discount(r: &CompiledRules, s: &GameState, city: &crate::state::City, k: UnitKind) -> i32 {
    let mut ctx = EvalContext::for_city(city.owner, city.id);
    ctx.unit.target = Some(k);
    modifiers::sum_i32(r, s, TargetKind::City, Channel::FormationDiscount, &ctx)
}
/// Pre-filter the construction menu before expanding units into ranks.
/// Unit-specific eligibility and domain discounts remain in check_item.
pub fn training_ranks(
    r: &CompiledRules,
    s: &GameState,
    city: &crate::state::City,
) -> [Option<MilitaryFormation>; 2] {
    let Some(p) = s.players().get(city.owner) else {
        return [None; 2];
    };
    let offers = |mods: &[c6_rules::ModifierDef]| {
        mods.iter().any(|m| m.channel == Channel::FormationDiscount)
    };
    if !city
        .buildings
        .iter_ones()
        .any(|i| !city.pillaged_buildings.contains(i) && offers(&r.buildings[i].modifiers))
        && !city.districts.iter().any(|&id| {
            s.districts().get(id).is_some_and(|d| {
                d.completed && !d.pillaged && offers(&r.district(d.kind).modifiers)
            })
        })
    {
        return [None; 2];
    }
    [MilitaryFormation::Corps, MilitaryFormation::Army].map(|rank| {
        [Domain::Land, Domain::Sea]
            .into_iter()
            .any(|dom| crate::combat::formations::unlocked(r, p, dom, rank))
            .then_some(rank)
    })
}

pub(super) fn can_train_formation(
    r: &CompiledRules,
    s: &GameState,
    city: &crate::state::City,
    k: UnitKind,
    rank: MilitaryFormation,
) -> bool {
    let Some(unit) = r.units.get(k.index()) else {
        return false;
    };
    unit.melee > 0
        && unit.can_form_military_formation()
        && (unit.domain != Domain::Sea || super::super::placement::can_train_naval(r, s, city))
        && s.players()
            .get(city.owner)
            .is_some_and(|player| crate::combat::formations::unlocked(r, player, unit.domain, rank))
        && discount(r, s, city, k) > 0
}

/// Both production and strategic costs subtract the truncated Q8 discount.
pub(crate) fn formation_price(
    r: &CompiledRules,
    s: &GameState,
    city: &crate::state::City,
    item: ProductionItem,
    base: i32,
) -> i32 {
    if let ProductionItem::Formation { kind, rank } = item {
        let full = base * rank.resource_multiplier();
        return full - full * (discount(r, s, city, kind) * 256 / 100) / 256;
    }
    base
}

/// Whole production before formation and Congress modifiers. Player::Units
/// scales the escalated cost, including all previously built copies.
pub fn current_unit_cost(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    kind: UnitKind,
) -> i32 {
    let def = rules.unit(kind);
    let cost = if let Some(percent) = def.progress_target_percent {
        let progress = super::super::actions::progress_percent(rules, state, player_id) as i32;
        super::super::production::scaled_value(def.cost, percent, progress)
    } else {
        let built = state
            .players()
            .get(player_id)
            .map_or(0, |p| p.unit_built_count(kind)) as i32;
        def.cost + def.cost_progression * built
    };
    // Unlike the initial table, RecomputeCost drops the start-era rate.
    // Every non-Ancient opening recomputes after granting prior techs.
    state.game_speed().adjust(cost)
}

/// XP2 reads the player's live price by unit type even for an inactive
/// order. Only the quote changes. Progress is shared by ranks and can
/// include a signed carry from the predecessor.
pub(crate) fn refresh_city_unit_prices(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: CityId,
    affected: impl Fn(UnitKind) -> bool,
) {
    let Some(city) = w.state().cities().get(id) else {
        return;
    };
    let mut changes = Vec::new();
    for (suspended, orders) in [(false, &city.queue), (true, &city.suspended)] {
        for (index, order) in orders.iter().enumerate() {
            if order.item.unit().is_some_and(&affected) {
                let cost = city_production_cost_hundredths(r, w.state(), city, order.item);
                if cost != order.cost {
                    changes.push((suspended, index, cost));
                }
            }
        }
    }
    if !changes.is_empty() {
        w.edit_city(id, |city| {
            for (suspended, index, cost) in changes {
                let orders = if suspended {
                    &mut city.suspended
                } else {
                    &mut city.queue
                };
                orders[index].cost = cost;
            }
        });
    }
}

pub(super) fn refresh_unit_prices(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    affected: impl Fn(UnitKind) -> bool,
) {
    let Some(player) = w.state().players().get(owner) else {
        return;
    };
    for id in player.cities.clone() {
        refresh_city_unit_prices(r, w, id, &affected);
    }
}

/// SetTech and SetCivic recompute unit costs before the next production credit.
pub(crate) fn refresh_research_prices(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    refresh_unit_prices(r, w, owner, |k| r.unit(k).progress_target_percent.is_some());
}

/// Production cost before city-specific discounts. Use
/// `city_production_cost_hundredths` for a queue or a purchase.
pub fn production_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    item: ProductionItem,
) -> i32 {
    production_cost(rules, state, player_id, None, item)
}
fn production_cost(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    city: Option<&crate::state::City>,
    item: ProductionItem,
) -> i32 {
    let speed = state.game_speed();
    match item {
        ProductionItem::RepairDistrict(id) => state.districts().get(id).map_or(0, |d| {
            let cost = super::super::district_cost::price(rules, state, player_id, d.kind, d.plot);
            if super::super::zoning::tracked(rules, d.kind)
                && let Some(c) = state.cities().get(d.city)
            {
                super::super::zoning::quote(state, c, d.kind, item, cost).cost
            } else {
                super::super::district_cost::repair(cost)
            }
        }),
        ProductionItem::Unit(kind) | ProductionItem::Formation { kind, .. } => {
            let def = rules.unit(kind);
            let cost = current_unit_cost(rules, state, player_id, kind);
            let cost = city.map_or_else(
                || cost * item.rank().resource_multiplier(),
                |city| formation_price(rules, state, city, item, cost),
            );
            super::super::congress::price(
                state,
                player_id,
                def,
                UnitCost::Production,
                i64::from(cost.max(1)),
            ) as i32
                * 100
        }
        ProductionItem::Building(kind) | ProductionItem::RepairBuilding(kind) => {
            let def = rules.building(kind);
            let multiplier = city
                .filter(|_| def.blocks_coastal_flooding)
                .map_or(1, |city| crate::climate::coast::multiplier(state, city));
            let whole = state
                .start_era()
                .opening()
                .production_cost(speed.adjust(def.cost * multiplier));
            if matches!(item, ProductionItem::RepairBuilding(_))
                && !city.is_some_and(|c| c.full_cost_repairs.contains(kind.index()))
            {
                if let Some((_, credit)) = city
                    .and_then(|c| c.barrier_repair_credit)
                    .filter(|&(k, _)| k == kind)
                {
                    (whole * 100 - credit).max(0)
                } else {
                    super::super::district_cost::repair(whole)
                }
            } else {
                whole * 100
            }
        }
        ProductionItem::District { kind, plot } => {
            city.map_or_else(
                || super::super::district_cost::price(rules, state, player_id, kind, plot),
                |c| super::super::district_cost::city_price(rules, state, c, kind),
            ) * 100
        }
        ProductionItem::Wonder { kind, .. } => {
            let whole = state
                .start_era()
                .opening()
                .production_cost(speed.adjust(rules.wonder(kind).cost))
                .max(1);
            if city.is_some_and(|c| state.wonder_city(kind) == Some(c.id))
                && state.board().wonder_repair_credit(kind)
            {
                super::super::district_cost::repair(whole)
            } else {
                whole * 100
            }
        }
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
            speed.adjust(cost).max(1) * 100
        }
    }
}

/// Use the owning city for variable building costs, including flood barriers.
pub fn city_production_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city: &crate::state::City,
    item: ProductionItem,
) -> i32 {
    if let ProductionItem::Project(k) = item
        && rules.project(k).repair_outer_defenses
    {
        return super::super::defenses::cost(state, city);
    }
    production_cost(rules, state, city.owner, Some(city), item)
}

/// The barracks and stable requirement is a single OR, regardless of
/// how many copies of these buildings or their replacements are present.
pub(crate) fn military_tiers(r: &CompiledRules, c: &crate::state::City) -> i32 {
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

fn military_discount(r: &CompiledRules, s: &GameState, c: &crate::state::City, k: UnitKind) -> i32 {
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
        ProductionItem::District { kind, plot } => {
            super::super::purchases::gold_district_cost(rules, state, city_id, kind, plot)
        }
        ProductionItem::Building(b) if !rules.buildings.get(b.index())?.gold_purchase => None,
        ProductionItem::Unit(k) | ProductionItem::Formation { kind: k, .. }
            if rules.units.get(k.index()).is_none_or(|d| {
                d.flags.spy
                    || d.flags.faith_purchase
                    || (d.domain == Domain::Air
                        && !crate::combat::air::can_train_aircraft(rules, state, city_id))
            }) =>
        {
            None
        }
        ProductionItem::Formation { kind, rank }
            if !can_train_formation(rules, state, state.cities().get(city_id)?, kind, rank) =>
        {
            None
        }
        ProductionItem::Unit(_)
        | ProductionItem::Formation { .. }
        | ProductionItem::Building(_) => {
            let city = state.cities().get(city_id)?;
            let owner = city.owner;
            if let Some(k) = item.unit()
                && !super::super::placement::can_purchase_unit(rules, state, city, rules.unit(k))
            {
                return None;
            }
            if !stockpile::can_purchase(rules, state, state.players().get(owner)?, city_id, item) {
                return None;
            }
            if let ProductionItem::Building(b) = item
                && super::super::congress::banned(rules, state, owner, b)
            {
                return None;
            }

            let mut ctx = EvalContext::for_city(owner, city_id);
            let unit_discount = if let Some(k) = item.unit() {
                ctx.unit.target = Some(k);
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
            if let ProductionItem::Building(k) = item {
                return Some(super::super::purchases::building_price(
                    state,
                    rules.building(k).cost,
                    true,
                    disc as i32,
                ));
            }
            let prod = i64::from(city_production_cost_hundredths(rules, state, city, item));
            let gold = (prod * 4 * (100 - disc) / 10000).max(1);
            let gold = if let Some(k) = item.unit() {
                super::super::congress::price(state, owner, rules.unit(k), UnitCost::Gold, gold)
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
    faith_order_cost(rules, state, city_id, ProductionItem::Unit(unit_kind))
}

pub fn faith_order_cost(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
) -> Result<i64, &'static str> {
    let unit_kind = item.unit().ok_or("not a unit")?;
    let city = state.cities().get(city_id).ok_or("unknown city")?;
    if let ProductionItem::Formation { rank, .. } = item
        && !can_train_formation(rules, state, city, unit_kind, rank)
    {
        return Err("formation training unavailable");
    }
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
        ctx.unit.target = Some(unit_kind);
        if !modifiers::has_flag(rules, state, c6_rules::RuleFlag::FaithUnit, &ctx) {
            return Err("monastery requires Warrior Monks and a Temple");
        }
    }
    if !stockpile::can_purchase(rules, state, p, city_id, item) {
        return Err("insufficient strategic resource");
    }
    if def.faith_cost <= 0 {
        let mut ctx = EvalContext::for_city(city.owner, city_id);
        ctx.unit.target = Some(unit_kind);
        if !modifiers::has_flag(rules, state, c6_rules::RuleFlag::FaithUnit, &ctx)
            && !modifiers::has_flag(rules, state, c6_rules::RuleFlag::FaithMilitaryUnit, &ctx)
        {
            return Err("unit cannot be purchased with faith");
        }
        can_produce(rules, state, city_id, item)?;
    }
    // XP2 Purchase runs CanTrain even for units that can only be
    // bought with faith. None of those units requires an air base.
    if def.flags.faith_purchase && !super::training::training_site(rules, state, city, def) {
        return Err("training district unavailable");
    }
    // CanTrain checks the specific building, not the district where it
    // stands. A damaged Holy Site can still leave an intact prerequisite
    // and a valid city-center placement.
    if def.religious_strength > 0 && city.majority_religion().is_none() {
        return Err("city has no majority religion");
    }
    if !super::super::placement::can_purchase_unit(rules, state, city, def) {
        return Err(if def.tracks_religion() {
            "Holy Site and city center occupied"
        } else {
            "unit purchase origin occupied"
        });
    }
    let mut ctx = EvalContext::for_city(city.owner, city_id);
    ctx.unit.target = Some(unit_kind);
    let mut founder_ctx = EvalContext::for_player(city.owner);
    founder_ctx.unit.target = Some(unit_kind);
    let discount = modifiers::sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::FaithPurchaseDiscount,
        &ctx,
    ) + modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::FaithPurchaseDiscount,
        &founder_ctx,
    );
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
    let production = i64::from(city_production_cost_hundredths(rules, state, city, item)) / 100;
    let faith = (2 * production * i64::from(100 - discount) / 100).max(1);
    let faith = super::super::congress::price(state, city.owner, def, UnitCost::Faith, faith);
    Ok((faith - faith % 5) * 100)
}
