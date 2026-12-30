//! Economic::Manager checks empire holdings, independently of whether
//! the player currently has a builder or a legal city for the enterprise.
use super::*;
use crate::state::reports::EnterpriseOpportunity::{self, *};
use c6_core::{ResourceKind, TechKind};
use c6_rules::{IndustryRules, works::Product};

fn eligible(
    r: &CompiledRules,
    s: &GameState,
    mode: &IndustryRules,
    p: &Player,
    h: &Holdings,
    k: ResourceKind,
    plot: Option<PlotId>,
) -> Option<EnterpriseOpportunity> {
    let i = k.index();
    let knows = |kind| {
        r.improvement(kind)
            .prereq_tech
            .is_some_and(|tech| p.has_tech(tech))
    };
    if h.corporations.contains(i) {
        return None;
    }
    if !h.industries.contains(i) {
        return (h.controlled[i] >= 2 && knows(mode.kind)).then_some(Industry(plot));
    }
    if !knows(mode.corporation) || super::corporation_site(r, s, p, mode, k).is_err() {
        return None;
    }
    if plot.is_some() && corporation(s, mode, k, None).is_some() {
        Some(Takeover)
    } else {
        Some(Corporation(plot))
    }
}

pub(crate) fn constructed(w: &mut WorldMut<'_>, plot: PlotId) {
    if w.runtime().recipient.is_none() {
        return;
    }
    let r = w.rules();
    let Some(mode) = &r.industry else { return };
    let s = w.state();
    let b = s.board();
    let (Some(kind), Some(builder), Some(k)) = (
        b.improvement(plot),
        b.improvement_owner(plot),
        b.resource(plot),
    ) else {
        return;
    };
    // OnImprovementConstructed returns after establishing the enterprise.
    if mode.enterprise(kind) || r.resource(k).class != ResourceClass::Luxury {
        return;
    }
    let Some(p) = s
        .players()
        .get(builder)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let h = holdings(r, s, p, mode);
    if let Some(event) = eligible(r, s, mode, p, &h, k, Some(plot)) {
        // Takeover is addressed to the builder. The two ordinary
        // notifications go to the owner of the improved plot.
        let recipient = if event == Takeover {
            Some(builder)
        } else {
            b.owner(plot)
        };
        if let Some(id) = recipient {
            w.notify(
                id,
                crate::Notice::EnterpriseOpportunity {
                    resource: k,
                    opportunity: event,
                },
            )
        }
    }
}

pub(crate) fn researched(w: &mut WorldMut<'_>, actor: PlayerId, tech: TechKind) {
    if w.runtime().recipient != Some(actor) {
        return;
    }
    let r = w.rules();
    let Some(mode) = &r.industry else { return };
    // Both passes of XP2 OnTechResearched listen for Currency. Economics
    // gates CanHaveCorporation but does not itself initiate a scan.
    if Some(tech) != r.improvement(mode.kind).prereq_tech {
        return;
    }
    let Some(p) = w
        .state()
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let h = holdings(r, w.state(), p, mode);
    let mut reports = Vec::new();
    for product in Product::RESOURCE_ORDER {
        let Some(&(_, k, _)) = mode.products.iter().find(|&&(_, _, q)| q == product) else {
            continue;
        };
        if let Some(event) = eligible(r, w.state(), mode, p, &h, k, None) {
            reports.push((k, event))
        }
    }
    reports.sort_by_key(|(_, event)| matches!(event, Corporation(_)));
    for (resource, event) in reports {
        w.notify(
            actor,
            crate::Notice::EnterpriseOpportunity {
                resource,
                opportunity: event,
            },
        )
    }
}
