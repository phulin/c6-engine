//! XP2 picks the best placeable tier before checking the unit's supplies.
//! A railroad cannot fall back to an ordinary road when fuel is short.
use crate::WorldMut;
use crate::state::{GameState, MomentKey};
use crate::{
    climate::{self, Usage},
    progression::ages::{self, Moment},
};
use c6_core::{BitSet, CityId, EntityId, MovementPoints, PlayerId, PlotId, RouteTier, UnitId};
use c6_rules::{CompiledRules, Era, StockIds};

pub fn repair(r: &CompiledRules, s: &GameState, actor: PlayerId, unit: UnitId) -> Option<PlotId> {
    let builder = super::actions::available_builder(r, s, actor, unit)?;
    s.board()
        .is_route_pillaged(builder.plot)
        .then_some(builder.plot)
}

pub struct PillageRoute {
    unit: UnitId,
    plot: PlotId,
    cost: MovementPoints,
}

pub fn pillage(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Result<PillageRoute, &'static str> {
    let (plot, cost) = super::actions::pillage_cost(r, s, actor, unit)?;
    let b = s.board();
    // PillageRoute excludes every district, including the internal
    // district underlying both active and completed wonders.
    if b.has_structure(plot) || s.city_at_plot(plot).is_some() || b.route(plot) == RouteTier::None {
        return Err("no pillageable route");
    }
    Ok(PillageRoute { unit, plot, cost })
}

impl PillageRoute {
    pub(crate) fn apply(self, rules: &CompiledRules, world: &mut WorldMut<'_>) {
        world.set_route_pillaged(self.plot, true);
        crate::movement::spend_unit_moves(rules, world, self.unit, self.cost);
    }
}

fn road(era: Era) -> RouteTier {
    match era {
        Era::Ancient => RouteTier::Ancient,
        Era::Classical | Era::Medieval | Era::Renaissance => RouteTier::Classical,
        Era::Industrial => RouteTier::Industrial,
        _ => RouteTier::Modern,
    }
}

// Only the owner of the plot supplies improved roads. Satrapies does
// not extend to railroads, which are marked BuildOnlyWithUnit.
fn best_road(r: &CompiledRules, s: &GameState, era: Era, plot: PlotId) -> Option<RouteTier> {
    let b = s.board();
    let base = road(era);
    if b.terrain(plot).is_water() || b.route_tier(plot) > base {
        return None;
    }
    let boost = b
        .owner(plot)
        .map_or(0, |owner| {
            crate::modifiers::sum_i32(
                r,
                s,
                c6_rules::TargetKind::Player,
                c6_rules::Channel::ImprovedRouteLevel,
                &crate::modifiers::EvalContext::for_player(owner),
            )
        })
        .max(0);
    Some(match base as i32 + boost {
        2 => RouteTier::Classical,
        3 => RouteTier::Industrial,
        4 => RouteTier::Modern,
        _ => base,
    })
}

// BuildImprovementAdjacent installs the best unit route for free.
// No responsible player is attributed to this route change, so it
// cannot fire a railroad connection moment.
pub(super) fn tunnel(
    r: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: PlotId,
) {
    let s = w.state();
    let Some(player) = s.players().get(actor) else {
        return;
    };
    let tier = if player.has_tech(ids.steam_power) {
        RouteTier::Railroad
    } else {
        best_road(r, s, player.era, plot).unwrap_or(RouteTier::None)
    };
    if s.board().route_tier(plot) != tier {
        w.set_route(plot, tier);
    }
}

pub(crate) fn automatic(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, plot: PlotId) {
    let s = w.state();
    if let Some(era) = s.players().get(actor).map(|p| p.era)
        && let Some(tier) = best_road(r, s, era, plot)
    {
        install(r, w, actor, plot, tier);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildRoute {
    pub tier: RouteTier,
    unit: UnitId,
    plot: PlotId,
}

pub fn prepare(
    r: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<BuildRoute> {
    let u = s.units().get(unit)?;
    let plot = u.plot;
    let b = s.board();
    if u.owner != actor || !r.unit(u.kind).flags.engineer || b.terrain(plot).is_water() {
        return None;
    }
    let player = s.players().get(actor)?;
    let tier = if player.has_tech(ids.steam_power) {
        if [ids.iron, ids.coal]
            .into_iter()
            .any(|resource| super::stockpile::available(player, resource) < 1)
        {
            return None;
        }
        RouteTier::Railroad
    } else {
        if u.charges == 0 {
            return None;
        }
        best_road(r, s, player.era, plot)?
    };
    (tier > b.route_tier(plot)).then_some(BuildRoute { unit, plot, tier })
}
impl BuildRoute {
    pub(crate) fn apply(
        self,
        r: &CompiledRules,
        ids: StockIds,
        w: &mut WorldMut<'_>,
        actor: PlayerId,
    ) {
        // BuildRoute resolves in Start. With no movement the operation
        // is deleted immediately, leaving the issuer's HOLD activity.
        if w.state().units().get(self.unit).unwrap().movement.is_zero() {
            w.edit_unit(self.unit, |u| {
                u.standing_order = crate::state::StandingOrder::Skip
            });
        }
        install(r, w, actor, self.plot, self.tier);
        if self.tier != RouteTier::Railroad {
            super::consume_builder_charge(r, w, self.unit);
            return;
        }
        for resource in [ids.iron, ids.coal] {
            w.player_mut(actor).unwrap().strategic_stock_mut()[resource.index()] -= 1;
            climate::consume(r, w, actor, resource, 1, Usage::Route);
        }
        super::allocate_luxuries(r, w, actor);
        crate::movement::finish_unit_moves(w, self.unit);
    }
}

/// City centers are traversable regardless of ownership or tier. Other
/// plots need the installed railroad, including track awaiting repair.
fn connected_cities(s: &GameState, actor: PlayerId, start: PlotId) -> Option<[CityId; 2]> {
    let b = s.board();
    if !b
        .geometry()
        .neighbors_raw(start)
        .into_iter()
        .filter_map(PlotId::into_option)
        .any(|p| b.route_tier(p) == RouteTier::Railroad || s.city_at_plot(p).is_some())
    {
        return None;
    }
    let mut seen = BitSet::new(b.plot_count());
    let mut stack = vec![start];
    let mut first = None;
    while let Some(p) = stack.pop() {
        if !seen.insert(p.index()) {
            continue;
        }
        if let Some((id, city)) = s.city_at_plot(p) {
            if city.owner == actor {
                if let Some(other) = first {
                    return Some([other, id]);
                }
                first = Some(id);
            }
        } else if b.route_tier(p) != RouteTier::Railroad {
            continue;
        }
        // XP2 FindTwoCitiesConnectedByRoute recurses in IterateNeighbors
        // order. Reverse just this batch for the LIFO stack. Marking on
        // pop allows a deeper branch to visit a queued sibling first.
        let base = stack.len();
        stack.extend(b.geometry().neighborhood(p, 1).skip(1));
        stack[base..].reverse();
    }
    None
}

fn install(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: PlotId,
    tier: RouteTier,
) {
    let b = w.state().board();
    if b.terrain(plot).is_water() || b.route_tier(plot) >= tier {
        return;
    }
    w.set_route(plot, tier);
    let s = w.state();
    let key = MomentKey::RailroadConnection;
    if (tier == RouteTier::Railroad || s.city_at_plot(plot).is_some())
        && s.players().get(actor).is_some_and(|p| p.cities.len() >= 2)
        && !s.history().contains(&(actor, key))
        && let Some(cities) = connected_cities(s, actor, plot)
    {
        ages::record_with_rules(r, w, actor, Moment::Railroad { plot, cities });
    }
}

/// Player era changes upgrade existing roads on owned plots. Pillage is
/// preserved by this pass, unlike ordinary construction.
pub(crate) fn upgrade(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, era: Era) {
    if !matches!(era, Era::Classical | Era::Industrial | Era::Modern) {
        return;
    }
    for i in 0..w.state().board().plot_count() {
        let p = PlotId::from_index(i);
        let b = w.state().board();
        if b.owner(p) == Some(actor)
            && b.route_tier(p) != RouteTier::None
            && let Some(tier) = best_road(r, w.state(), era, p)
            && b.route_tier(p) < tier
        {
            let pillaged = b.is_route_pillaged(p);
            install(r, w, actor, p, tier);
            if pillaged {
                w.set_route_pillaged(p, true);
            }
        }
    }
}
