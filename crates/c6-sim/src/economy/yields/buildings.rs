//! Local building yields and the district policies that multiply them.
use crate::modifiers::Evaluation;
use crate::state::GameState;
use c6_core::{BuildingKind, CityId, Yields};
use c6_rules::{
    BuildingDef,
    Channel::*,
    CompiledRules, DistrictCopy,
    DistrictRole::{self, *},
    ModifierOp, Predicate,
    TargetKind::City,
};

/// CityHasHighAdjacencyDistrict uses the district's yield without multipliers.
pub(super) fn policy_percent(mut ctx: Evaluation, role: DistrictRole, raw: Yields) -> i32 {
    ctx.adjacency = adjacency_value(role, raw);
    let erased = ctx
        .city()
        .and_then(|c| c.erased_building_percent.iter().find(|(k, _)| *k == role))
        .map_or(0, |&(_, n)| n);
    ctx.sum_i32(City, BuildingYieldPercent) - erased
}

pub(in crate::economy) fn adjacency_value(role: DistrictRole, raw: Yields) -> i32 {
    (match role {
        Campus => raw.science,
        CommercialHub => raw.gold,
        TheaterSquare => raw.culture,
        HolySite => raw.faith,
        _ => return 0,
    }) / 100
}

// ApplyYieldModifiers reads the building's own plot before policy
// percentages. Capturing the city changes the bonus, not the feature.
pub(in crate::economy) fn feature_yields(
    s: &GameState,
    city: &crate::state::City,
    b: &BuildingDef,
) -> Yields {
    let r = s.rules();
    let Some(leader) = s
        .players()
        .get(city.owner)
        .and_then(|p| r.leader(p.leader))
        .filter(|l| !l.building_feature_yields.is_empty())
    else {
        return Yields::ZERO;
    };
    let Some(plot) = city.building_plot(b.kind).or_else(|| {
        crate::economy::construction::buildings::district(s, city, b.kind).map(|d| d.plot)
    }) else {
        return Yields::ZERO;
    };
    let feature = s.board().feature(plot);
    leader
        .building_feature_yields
        .iter()
        .find_map(|&(f, y)| (feature == f).then_some(y))
        .unwrap_or(Yields::ZERO)
}

// Apply the signed difference even for previews of unbuilt buildings.
pub(in crate::economy) fn local_changes(
    s: &GameState,
    city: &crate::state::City,
    b: &BuildingDef,
) -> Yields {
    let r = s.rules();
    let mut y = Yields::ZERO;
    let Some(p) = s.players().get(city.owner) else {
        return y;
    };
    // The recipient's trait is already attached before CopyBuildings.
    // Its grant only survives in never-transferred cities.
    let traits = r.modifiers.traits(p.leader, City, BuildingYieldChange);
    for m in r
        .modifiers
        .slice(City, BuildingYieldChange)
        .iter()
        .chain(traits)
    {
        if let (Predicate::HasBuilding(kind), ModifierOp::AddYields(extra)) =
            (&m.def.predicate, &m.def.op)
            && (*kind == b.kind || b.replaces == Some(*kind))
        {
            match m.source {
                c6_rules::ModifierSource::Belief(..)
                    if !city.erased_follower_yields
                        && Evaluation::for_city(s, city.id).attached(m) =>
                {
                    y += *extra;
                }
                c6_rules::ModifierSource::Policy(card) => {
                    if p.has_policy_effects(card) {
                        y += *extra;
                    }
                    if city.erased_building_cards.contains(card.index()) {
                        y -= *extra;
                    }
                }
                c6_rules::ModifierSource::Civilization(_) | c6_rules::ModifierSource::Leader(_)
                    if city.ownership_generation == 0 =>
                {
                    y += *extra
                }
                _ => {}
            }
        }
    }
    y
}

// CalculateYieldFromOwnedBuilding adds elapsed world eras before policy
// percentages. New construction and repairs start in the current era.
pub(super) fn intrinsic(s: &GameState, city: &crate::state::City, b: &BuildingDef) -> Yields {
    let mut y = b.yields + feature_yields(s, city, b) + local_changes(s, city, b);
    if b.faith_per_era > 0 && city.has_operating_building(b.kind) {
        let built = city
            .building_eras
            .iter()
            .find(|(k, _)| *k == b.kind)
            .map_or(0, |(_, era)| *era as i32);
        y.faith += 100 * b.faith_per_era * (s.world_era() as i32 - built).max(0);
    }
    y
}

// ApplyYieldModifiers includes power and regular building changes before
// percentages. The normal city modifier pass already credits these once.
fn base(s: &GameState, ctx: &Evaluation, b: &BuildingDef, powered: bool) -> Yields {
    let mut base = ctx.city().map_or(b.yields, |city| intrinsic(s, city, b));
    for (i, m) in b.modifiers.iter().enumerate() {
        if m.channel == YieldFlat
            && m.target == City
            && let ModifierOp::AddYields(v) = m.op
            && if m.predicate == Predicate::CityPowered {
                powered
            } else {
                ctx.condition(c6_rules::ModifierSource::Building(b.kind), i)
            }
        {
            base += v;
        }
    }
    base
}

pub(super) fn policy_bonus(
    s: &GameState,
    ctx: &Evaluation,
    b: &BuildingDef,
    percent: i32,
    power: &mut Yields,
) -> Yields {
    let r = s.rules();
    let ordinary = multiply(r, b, base(s, ctx, b, false), percent);
    if b.modifiers
        .iter()
        .any(|m| m.predicate == Predicate::CityPowered)
    {
        *power += multiply(r, b, base(s, ctx, b, true), percent) - ordinary;
    }
    ordinary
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
pub fn building_output(s: &GameState, id: CityId, kind: BuildingKind) -> Option<Yields> {
    let c = s.cities().get(id)?;
    let happiness = super::happiness_yield(c, super::city_net_amenities(s, id));
    project_building(s, id, kind, happiness)
}

/// CityBuild reads the yield modifiers before the city applies its
/// happiness adjustment. Amenities have a separate valuation.
pub fn building_output_before_happiness(
    s: &GameState,
    id: CityId,
    kind: BuildingKind,
) -> Option<Yields> {
    let city = s.cities().get(id)?;
    let b = s.rules().buildings.get(kind.index())?;
    Some(b.yields + local_changes(s, city, b))
}

fn project_building(
    s: &GameState,
    id: CityId,
    kind: BuildingKind,
    happiness: i32,
) -> Option<Yields> {
    let r = s.rules();
    let c = s.cities().get(id)?;
    let b = r.buildings.get(kind.index())?;
    let mut ctx = Evaluation::for_city(s, id);
    let flat = |channel, ctx: &Evaluation| ctx.sum_i32(City, channel);
    let local = ctx.sum_yields(City, LocalYieldPercent);
    let pct = flat(YieldPercent, &ctx) + happiness;
    // No new fuel conversion takes place in a preview. Add the load
    // exactly once, including when repairing a pillaged building.
    let demand = c.required_power(r).saturating_add(
        if c.has_operating_building(kind) || c.pending_power_changes.contains(kind.index()) {
            0
        } else {
            b.power_demand
        },
    );
    let powered = b.power_demand > 0 && crate::economy::power::covers(s, c, demand);
    let role = r.district(b.district).role;
    let district = crate::economy::construction::buildings::district(s, c, kind);
    let mut y = if b.regional.is_some() {
        crate::economy::regional::output(s, c, b, district, true, powered)
    } else {
        base(s, &ctx, b, powered)
    };
    // Some city grants depend on operating this building.
    // The city pass already credits YieldFlat once. Include the prospective
    // building here even before it exists or its repair finishes.
    let grants = |p: &Predicate| matches!(p, Predicate::HasBuilding(k) if s.mapped_building(c.owner, *k) == kind);
    let owner = s.players().get(c.owner)?;
    let traits = r
        .modifiers
        .traits(owner.leader, City, YieldFlat)
        .iter()
        .map(|m| &m.def);
    let policies = owner
        .active_policies
        .iter()
        .filter(|&&k| owner.has_policy_effects(k))
        .flat_map(|&k| &r.policy(k).modifiers);
    for m in policies.chain(traits) {
        if m.target == City
            && m.channel == YieldFlat
            && let ModifierOp::AddYields(extra) = m.op
            && (grants(&m.predicate)
                || matches!(&m.predicate, Predicate::Any(options) if options.iter().any(grants)))
        {
            y += extra;
        }
    }
    if let Some(d) = district {
        ctx.plot = Some(d.plot);
        let (raw, adj) = if d.pillaged {
            (Yields::ZERO, Yields::ZERO)
        } else {
            super::districts::output(d, ctx)
        };
        let boost = policy_percent(ctx, role, raw);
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
    let schedule = Schedule::new(s, c.owner);
    let order = c.active_order().map(|o| o.item);
    let production = Schedule::production_category(order);
    y += schedule.building(s, c, b, production);
    let mut local = local + schedule.percent(c);
    local.production +=
        super::production_kind_percent(&ctx, order, schedule.production_q8(c, production));
    let mut income = super::IncomeQ8::flat(y);
    income.modify(
        local,
        pct,
        owner.leader == Some(c6_rules::Leader::MenelikII) && s.board().is_hills(c.plot),
    );
    y.food = (super::rate(super::ticks(y.food), local.food) * 100 / 256) as i32;
    // Use the live city's signed Q8 adjustment before converting to hundredths.
    let production = super::rate(super::ticks(y.production), pct + local.production);
    y.production = (production * 100 / 256) as i32;
    Some(income.hundredths(y))
}
