//! Capture neighboring territory when a qualifying district or improvement completes.
use crate::WorldMut;
use crate::modifiers::Evaluation;
use crate::state::ProductionItem;
use c6_core::{CityId, EntityId, PlayerId, PlotId};
use c6_rules::RuleFlag;

// BuildImprovement checks the unit owner's triggers. DoCultureBombAt
// awards land to the owning city, which may belong to a city-state.
pub(super) fn improvement(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    city: CityId,
    plot: PlotId,
    origin: PlotId,
) {
    let r = w.rules();
    // Adjacent construction tests the new improvement but triggers
    // DoCultureBombAt at the unit's location.
    let mut ctx = Evaluation::for_player(r, w.state(), actor);
    ctx.plot = Some(plot);
    let capture = ctx.has_flag(RuleFlag::ImprovementCultureBombOwned);
    if capture || ctx.has_flag(RuleFlag::ImprovementCultureBombUnowned) {
        annex(w, city, origin, capture);
    }
}

pub(super) fn district(w: &mut WorldMut<'_>, city: CityId, plot: PlotId) {
    let r = w.rules();
    let s = w.state();
    let Some(c) = s.cities().get(city) else {
        return;
    };
    let role = s
        .board()
        .district(plot)
        .and_then(|id| s.districts().get(id))
        .map(|d| r.district(d.kind).role);
    let mut ctx = Evaluation::for_city(r, s, c.owner, city);
    ctx.plot = Some(plot);
    let capture = s
        .congress()
        .outcome(crate::state::congress::Target::Borders(c.owner))
        == Some(true)
        || ctx.has_flag(RuleFlag::DistrictCultureBombOwned)
        || (role == Some(c6_rules::DistrictRole::HolySite) && ctx.has_flag(RuleFlag::HolySiteBomb));
    // MAJOR_PLAYERS_ACTIVATE_PRESERVE_CULTURE_BOMB attaches only to
    // COLLECTION_MAJOR_PLAYERS. An independent owned-territory trigger
    // takes priority over the Preserve's vacant-land trigger.
    let vacant = role == Some(c6_rules::DistrictRole::Preserve)
        && s.players()
            .get(c.owner)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::Major);
    if capture || vacant {
        annex(w, city, plot, capture);
    }
}

fn annex(w: &mut WorldMut<'_>, city: CityId, plot: PlotId, capture: bool) {
    let r = w.rules();
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let owner = c.owner;
    let center = c.plot;
    let mut ctx = Evaluation::for_city(r, w.state(), owner, city);
    ctx.plot = Some(plot);
    let converts = ctx.has_flag(RuleFlag::CultureBombConversion);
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
            || s.completed_wonder_at(p).is_some()
            || s.in_park(p)
        {
            continue;
        }
        let Some(previous) = b.owner(p) else {
            super::borders::annex(w, city, p);
            continue;
        };
        if !capture {
            continue;
        }
        let Some(loser) = b.city_owner(p) else {
            continue;
        };
        let improvement = super::borders::FormerImprovement::at(s, p);
        let mut advance = false;
        if b.wonder_site(p).is_some() {
            super::wonder_construction::resolve_site(w, p);
            advance = super::queue::retain_orders(
                w,
                loser,
                |order| !matches!(order.item, ProductionItem::Wonder { plot, .. } if plot == p),
            );
        } else if let Some(id) = b.district(p) {
            let Some(d) = s.districts().get(id).copied() else {
                continue;
            };
            if d.completed {
                continue;
            }
            advance = super::district_loss::by_type(w, d);
        } else if improvement.is_some() {
            // Destruction removes the old supply before AnnexPlot runs
            // either city's worker pass. Pillage already removed it.
            let intact = !b.is_improvement_pillaged(p);
            w.remove_improvement(p);
            if intact {
                super::site_supply_changed(w, p);
            }
        }
        super::borders::annex(w, city, p);
        if let Some(site) = improvement {
            site.restore(w, false);
            if w.state().board().improvement(p).is_some() {
                super::reassign_citizens(w, city);
            }
        }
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
                let amount = w
                    .cities()
                    .get(loser)
                    .unwrap()
                    .pressure_needed_q8(id)
                    .saturating_mul(2);
                crate::progression::religion::benefits::add_pressure(w, loser, None, id, amount);
            }
        }
        if advance {
            super::queue::activate_front(w, loser);
        }
        let mut history = w.state().diplomacy().get(owner, previous).history;
        if history.tiles_culture_bombed == 0 {
            // The requirement becomes AlwaysMet on the first stolen tile.
            crate::diplomacy::opinion::incident(
                w,
                previous,
                owner,
                c6_rules::modifier::opinion::Opinion::CultureBomb,
            );
        }
        history.tiles_culture_bombed += 1;
        w.set_diplomatic_history(owner, previous, history);
    }
}
