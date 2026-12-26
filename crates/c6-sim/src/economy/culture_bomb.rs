//! Capture neighboring territory when a qualifying district or improvement completes.
use crate::modifiers::{self, EvalContext};
use c6_core::{CityId, EntityId, ImprovementKind, PlotId};
use c6_rules::{CompiledRules, RuleFlag};
use c6_state::{ProductionItem, WorldMut};

pub(super) fn trigger(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, plot: PlotId) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let owner = c.owner;
    let center = c.plot;
    let mut ctx = EvalContext::for_city(owner, city);
    ctx.plot = Some(plot);
    let capture = if w.state().board().improvement(plot).is_some() {
        modifiers::has_flag(r, w.state(), RuleFlag::ImprovementCultureBombOwned, &ctx)
    } else {
        w.state()
            .congress()
            .outcome(c6_state::congress::Target::Borders(owner))
            == Some(true)
            || modifiers::has_flag(r, w.state(), RuleFlag::DistrictCultureBombOwned, &ctx)
            || (w
                .state()
                .board()
                .district(plot)
                .and_then(|id| w.state().districts().get(id))
                .is_some_and(|d| r.district(d.kind).role == c6_rules::DistrictRole::HolySite)
                && modifiers::has_flag(r, w.state(), RuleFlag::HolySiteBomb, &ctx))
    };
    // Preserve claims only vacant territory unless a separate trigger
    // (for example Border Control Treaty) also permits owned land.
    if !capture
        && !w
            .state()
            .board()
            .district(plot)
            .and_then(|id| w.state().districts().get(id))
            .is_some_and(|d| r.district(d.kind).role == c6_rules::DistrictRole::Preserve)
    {
        return;
    }
    let converts = modifiers::has_flag(r, w.state(), RuleFlag::CultureBombConversion, &ctx);
    for p in w
        .state()
        .board()
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        let s = w.state();
        let b = s.board();
        if b.owner(p) == Some(owner)
            || b.geometry().distance(center, p) > 3
            || b.wonder(p).is_some()
            || s.in_park(p)
        {
            continue;
        }
        let Some(previous) = b.owner(p) else {
            crate::climate::coast::claim(r, w, city, p);
            crate::world::activate_annexed_plot(r, w, p);
            continue;
        };
        if !capture {
            continue;
        }
        let Some(loser) = b.city_owner(p) else {
            continue;
        };
        let improvement = b.improvement(p);
        let pillaged = b.is_improvement_pillaged(p);
        if b.wonder_site(p).is_some() {
            super::wonder_construction::resolve_site(r, w, p, false);
        } else if let Some(id) = b.district(p) {
            let Some(d) = s.districts().get(id) else {
                continue;
            };
            if d.completed {
                continue;
            }
            let kind = d.kind;
            w.remove_district(id);
            super::district_cost::refresh_type(r, w, previous, kind);
        } else if improvement.is_some() {
            w.set_improvement(p, ImprovementKind::NONE);
        }
        crate::climate::coast::claim(r, w, city, p);
        // XP2 checks the founder flag, but exports the current majority,
        // which can be foreign or unaffiliated.
        if converts
            && let Some(player) = w
                .state()
                .players()
                .get(owner)
                .filter(|p| p.religion.is_some())
        {
            let faith = crate::progression::culture::majority_religion(w.state(), player);
            if w.state()
                .cities()
                .get(loser)
                .is_some_and(|c| c.majority_religion() != faith)
            {
                let id = faith.unwrap_or(c6_core::ReligionId::NONE);
                crate::progression::religion::benefits::change(r, w, loser, |c| {
                    c.add_pressure_q8(id, c.pressure_needed_q8(id).saturating_mul(2));
                });
            }
        }
        let keep = |order: &c6_state::ProductionOrder| !matches!(order.item, ProductionItem::Wonder { plot, .. } | ProductionItem::District { plot, .. } if plot == p);
        w.edit_city(loser, |c| {
            c.queue.retain(keep);
            c.suspended.retain(keep);
        });
        super::queue::activate_front(r, w, loser);
        if let Some(k) = improvement
            && super::construction::improvement_site(r, w.state(), owner, p, k).is_ok()
        {
            w.set_improvement(p, k);
            crate::progression::constructed_improvement(r, w, p);
            if pillaged {
                w.set_improvement_pillaged(p, true);
            }
        }
        let mut history = w.state().diplomacy().get(owner, previous).history;
        history.tiles_culture_bombed += 1;
        w.set_diplomatic_history(owner, previous, history);
        super::reassign_citizens(r, w, loser);
    }
    super::reassign_citizens(r, w, city);
}
