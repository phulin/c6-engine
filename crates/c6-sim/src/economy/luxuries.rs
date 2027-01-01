//! XP2 distinguishes domestic copies available for export from imports
//! consumed at home. A treaty keeps delivering if its supplier is pillaged.
pub(crate) mod monopolies;
pub(super) use monopolies::takeover;
mod ranking;
use crate::state::{GameState, Player, PlayerKind};
use c6_core::{PlayerId, PlotId, ResourceKind};
use c6_rules::ResourceClass;
pub(super) use ranking::rank;

/// Both World Congress luxury effects target COLLECTION_MAJOR_PLAYERS.
pub(super) fn resolution(s: &GameState, owner: PlayerId, kind: ResourceKind) -> Option<bool> {
    if s.players().get(owner)?.kind != PlayerKind::Major {
        return None;
    }
    s.congress()
        .outcome(crate::state::congress::Target::Luxury(kind))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Supply {
    pub domestic: i32,
    pub exported: i32,
    pub imported: i32,
}
impl Supply {
    pub fn available(self) -> i32 {
        (self.domestic - self.exported).max(0)
    }
}

/// Amani copies only while established in a city belonging to an eligible
/// minor. The copy is independent of the ordinary suzerain transfer.
pub(crate) fn copies_from(
    s: &GameState,
    p: &Player,
    minor: &Player,
    title: c6_rules::GovernorPromotion,
) -> bool {
    p.alive
        && p.kind == PlayerKind::Major
        && minor.alive
        && minor.kind == PlayerKind::CityState
        && p.ambassador().is_some_and(|(city, _)| {
            p.has_established_promotion(city, title)
                && s.cities().get(city).is_some_and(|c| c.owner == minor.id)
        })
        && !s.diplomacy().get(p.id, minor.id).influence_blocked
}

/// UpdateSuzerain transfers non-accumulating resources only.
pub(crate) fn has_imports_for_patron(s: &GameState, minor: PlayerId) -> bool {
    inventory(s, minor, true)
        .iter()
        .any(|item| item.domestic > 0)
}

pub(crate) fn inventory(s: &GameState, player: PlayerId, bonus: bool) -> &[Supply; 64] {
    &s.derived().supply[player.index()].rows[usize::from(bonus)]
}

pub fn supply(s: &GameState, player: PlayerId, k: ResourceKind) -> Option<Supply> {
    let r = s.rules();
    if r.resources.get(k.index())?.class != ResourceClass::Luxury {
        return None;
    }
    s.players().get(player)?;
    Some(inventory(s, player, false)[k.index()])
}

pub(crate) fn extracted(s: &GameState, plot: PlotId, k: ResourceKind) -> bool {
    let r = s.rules();
    let b = s.board();
    b.district(plot)
        .and_then(|d| s.districts().get(d))
        .is_some_and(|d| d.completed && !d.pillaged)
        || b.improvement(plot).is_some_and(|kind| {
            !b.is_improvement_pillaged(plot)
                && (kind == r.resource(k).improvement_on(b.terrain(plot))
                    || r.industry
                        .as_ref()
                        .is_some_and(|i| i.enterprise(kind) && i.effects[k.index()].is_some()))
        })
}

/// Economic::Manager counts controlled deposits, including those of
/// suzerained minors. Imports, grants and exports do not enter that count.
pub(super) fn industry_site(
    s: &GameState,
    player: &Player,
    plot: PlotId,
    resource: Option<ResourceKind>,
    industry: &c6_rules::IndustryRules,
    upgrade: bool,
    clearing: bool,
) -> Result<PlotId, &'static str> {
    let b = s.board();
    let k = resource
        .filter(|k| industry.effects[k.index()].is_some())
        .ok_or("requires a luxury deposit")?;
    let city = b
        .city_owner(plot)
        .and_then(|id| s.cities().get(id))
        .ok_or("requires an owning city")?;
    if player.kind != PlayerKind::Major
        || city.owner != player.id
        || b.has_structure(plot)
        || b.has_camp(plot)
        || b.has_goody(plot)
    {
        return Err("requires an owned luxury site");
    }
    if upgrade {
        if b.improvement(plot) != Some(industry.kind) || b.is_improvement_pillaged(plot) {
            return Err("requires an intact Industry");
        }
        return monopolies::corporation_site(s, player, industry, k).map(|_| plot);
    }
    let removed = clearing.then_some(plot);
    for c in player.cities.iter().filter_map(|&id| s.cities().get(id)) {
        if c.territory.iter().any(|&site| {
            Some(site) != removed
                && b.improvement(site).is_some_and(|i| industry.enterprise(i))
                && (c.id == city.id || b.resource(site) == Some(k))
        }) {
            return Err("industry already established in city or on luxury");
        }
    }
    if monopolies::holdings_after_removal(s, player, industry, removed).controlled[k.index()] < 2 {
        return Err("requires two controlled luxury deposits");
    }
    Ok(plot)
}

#[cfg(test)]
pub(crate) mod reference {
    use super::*;
    fn domestic(
        s: &GameState,
        player: &Player,
        bonus: bool,
        mut add: impl FnMut(ResourceKind, i32),
    ) {
        let r = s.rules();
        for &(k, n) in &player.free_luxuries {
            add(k, i32::from(n));
        }
        let b = s.board();
        for &city in &player.cities {
            let Some(c) = s.cities().get(city) else {
                continue;
            };
            for &plot in &c.territory {
                let Some(k) = b.resource(plot) else {
                    continue;
                };
                let def = r.resource(k);
                if (def.class != ResourceClass::Luxury
                    && !(bonus && def.class == ResourceClass::Bonus))
                    || !s.sees_resource(player, def)
                {
                    continue;
                }
                if b.wonder(plot).is_some() || extracted(s, plot, k) {
                    add(k, 1);
                }
            }
        }
    }

    pub(crate) fn count(s: &GameState, p: &Player, bonus: bool) -> [Supply; 64] {
        let r = s.rules();
        let mut supply = [Supply::default(); 64];
        domestic(s, p, bonus, |k, n| supply[k.index()].domestic += n);
        if p.kind == PlayerKind::Major {
            for m in crate::modifiers::Evaluation::for_player(s, p.id).matching(
                c6_rules::TargetKind::Player,
                c6_rules::Channel::LuxuryImport,
            ) {
                if let c6_rules::ModifierOp::ResourceGrant(k, n) = m.def.op {
                    supply[k.index()].imported += n;
                }
            }
            for deal in s.diplomacy().deals().iter().filter(|d| d.active) {
                let (give, take) = if deal.from == p.id {
                    (&deal.terms.give, &deal.terms.request)
                } else if deal.to == p.id {
                    (&deal.terms.request, &deal.terms.give)
                } else {
                    continue;
                };
                for &(k, n) in &give.resources {
                    supply[k.index()].exported += i32::from(n);
                }
                for &(k, n) in &take.resources {
                    supply[k.index()].imported += i32::from(n);
                }
            }
            for (id, minor) in s
                .players()
                .iter()
                .filter(|(_, m)| m.kind == PlayerKind::CityState && m.alive)
            {
                // Influence transfers every non-accumulating resource to the
                // suzerain. Affluence is an independent luxury-only transfer.
                let patron = s.effective_envoys(p.id, id) >= 3 && s.suzerain(id) == Some(p.id);
                let copy = copies_from(s, p, minor, c6_rules::GovernorPromotion::Affluence);
                if patron || copy {
                    domestic(s, minor, bonus && patron, |k, n| {
                        let extra = copy && r.resource(k).class == ResourceClass::Luxury;
                        supply[k.index()].imported += n * (i32::from(patron) + i32::from(extra));
                    });
                }
            }
        }
        supply
    }
}
