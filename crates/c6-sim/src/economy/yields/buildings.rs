//! Local building yields and the district policies that multiply them.
use crate::modifiers::{self, EvalContext};
use c6_core::{BuildingKind, CityId, Yields};
use c6_rules::{
    BuildingDef,
    Channel::*,
    CompiledRules, DistrictCopy,
    DistrictRole::{self, *},
    ModifierOp, Predicate,
    TargetKind::City,
};
use c6_state::GameState;

/// CityHasHighAdjacencyDistrict uses the district's yield without multipliers.
pub(super) fn policy_percent(
    r: &CompiledRules,
    s: &GameState,
    mut ctx: EvalContext,
    role: DistrictRole,
    raw: Yields,
) -> i32 {
    ctx.adjacency = match role {
        Campus => raw.science,
        CommercialHub => raw.gold,
        TheaterSquare => raw.culture,
        HolySite => raw.faith,
        _ => return 0,
    } / 100;
    modifiers::sum_i32(r, s, City, BuildingYieldPercent, &ctx)
}

// ApplyYieldModifiers includes power and regular building changes before
// percentages. The normal city modifier pass already credits these once.
fn base(
    r: &CompiledRules,
    s: &GameState,
    ctx: &EvalContext,
    b: &BuildingDef,
    powered: Option<bool>,
) -> Yields {
    let mut base = b.yields;
    for m in &b.modifiers {
        if m.channel == YieldFlat
            && m.target == City
            && matches!(
                m.predicate,
                Predicate::CityPowered | Predicate::Retired(_) | Predicate::Always
            )
            && let ModifierOp::AddYields(v) = m.op
            && match (m.predicate == Predicate::CityPowered, powered) {
                (true, Some(value)) => value,
                _ => modifiers::predicate_matches(r, s, ctx, &m.predicate),
            }
        {
            base += v;
        }
    }
    base
}

pub(super) fn policy_bonus(
    r: &CompiledRules,
    s: &GameState,
    ctx: &EvalContext,
    b: &BuildingDef,
    percent: i32,
) -> Yields {
    multiply(r, b, base(r, s, ctx, b, None), percent)
}

fn multiply(r: &CompiledRules, b: &BuildingDef, y: Yields, percent: i32) -> Yields {
    let mut bonus = Yields::ZERO;
    match r.district(b.district).role {
        Campus => bonus.science = y.science * percent / 100,
        CommercialHub => bonus.gold = y.gold * percent / 100,
        TheaterSquare => bonus.culture = y.culture * percent / 100,
        HolySite => bonus.faith = y.faith * percent / 100,
        _ => {}
    }
    bonus
}

/// Project this building's own output in the current city, before changing
/// workers, power dispatch or amenities. Envoy grants follow building policy
/// bonuses, and are subject to the city's own yield percentages.
pub fn building_output(
    r: &CompiledRules,
    s: &GameState,
    id: CityId,
    kind: BuildingKind,
) -> Option<Yields> {
    let c = s.cities().get(id)?;
    let b = r.buildings.get(kind.index())?;
    let mut ctx = EvalContext::for_city(c.owner, id);
    let flat = |channel, ctx: &EvalContext| modifiers::sum_i32(r, s, City, channel, ctx);
    let local = modifiers::sum_yields(r, s, City, LocalYieldPercent, &ctx);
    let pct =
        flat(YieldPercent, &ctx) + super::amenity_modifiers(super::city_net_amenities(r, s, id)).1;
    // No new fuel conversion takes place in a preview. Add the load
    // exactly once, including when repairing a pillaged building.
    let demand = c
        .required_power(r)
        .saturating_add(if c.has_operating_building(kind) {
            0
        } else {
            b.power_demand
        });
    let powered = b.power_demand > 0 && crate::economy::power::covers(r, s, c, demand);
    let role = r.district(b.district).role;
    let district = c
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| {
            d.completed
                && !d.pillaged
                && (d.kind == b.district || r.district(d.kind).replaces == Some(b.district))
        });
    let mut y = if b.regional.is_some() {
        crate::economy::regional::output(r, s, c, b, district, true, powered)
    } else {
        base(r, s, &ctx, b, Some(powered))
    };
    // Choral Music and Feed the World change the building's own output.
    // The city pass already pays these through YieldFlat. In a preview,
    // test the prospective building even before construction or repair.
    if let Some(religion) = c.majority_religion().and_then(|id| s.religions().get(id))
        && let Some(follower) = r.beliefs.get(religion.follower_belief.index())
    {
        for m in &follower.modifiers {
            if m.target == City
                && m.channel == YieldFlat
                && let Predicate::HasBuilding(required) = m.predicate
                && (required == kind || b.replaces == Some(required))
                && let ModifierOp::AddYields(extra) = m.op
            {
                y += extra;
            }
        }
    }
    if let Some(d) = district {
        ctx.plot = Some(d.plot);
        let (raw, adj) = super::districts::output(&mut modifiers::YieldBatch::new(r, s), d, ctx);
        let boost = policy_percent(r, s, ctx, role, raw);
        if boost != 0 {
            y += multiply(r, b, y, boost);
        }
        if let Some(copy) = &b.district_copy {
            match copy {
                DistrictCopy::ScienceToFaith => y.faith += adj.science,
                DistrictCopy::GoldToProduction => y.production += adj.gold,
                DistrictCopy::ProductionToProduction => y.production += adj.production,
            }
        }
    }
    // Use the same production kind as the current city forecast. Kilwa
    // modifies both the building yield and its post-policy envoy grant.
    use crate::economy::envoys::Schedule;
    let schedule = Schedule::new(r, s, c.owner);
    let production = Schedule::production_category(c.active_order().map(|o| o.item));
    y += schedule.building(r, b, production);
    let local = local + schedule.percent(c, production);
    let mut income = super::IncomeQ8::flat(y);
    income.modify(local, pct);
    y.food = (super::rate(super::ticks(y.food), local.food) * 100 / 256) as i32;
    y.production = y.production * (100 + pct + local.production).max(0) / 100;
    Some(income.hundredths(y))
}
