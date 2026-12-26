//! XP2 distinguishes domestic copies available for export from imports
//! consumed at home. A treaty keeps delivering if its supplier is pillaged.
use c6_core::ResourceKind;
use c6_rules::{CompiledRules, ResourceClass};
use c6_state::{GameState, Player, PlayerKind};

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
    pub fn provides_amenities(self) -> bool {
        self.domestic > self.exported || self.imported > 0
    }
}

/// Amani copies only while established in a city belonging to an eligible
/// minor. The copy is independent of the ordinary suzerain transfer.
pub(super) fn copies_from(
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
        && s.diplomacy().get(p.id, minor.id).initiated_war.is_none()
}

fn domestic(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    include: impl Fn(c6_core::CityId) -> bool,
    bonus: bool,
    mut add: impl FnMut(ResourceKind, i32),
) {
    for &(k, n) in &player.free_luxuries {
        add(k, i32::from(n));
    }
    let b = s.board();
    for &city in &player.cities {
        if !include(city) {
            continue;
        }
        let Some(c) = s.cities().get(city) else {
            continue;
        };
        for &plot in &c.territory {
            let Some(k) = b.resource(plot) else {
                continue;
            };
            let def = r.resource(k);
            if (def.class != ResourceClass::Luxury && !(bonus && def.class == ResourceClass::Bonus))
                || !s.sees_resource(player, def)
            {
                continue;
            }
            let district = b
                .district(plot)
                .and_then(|d| s.districts().get(d))
                .is_some_and(|d| d.completed && !d.pillaged);
            if district
                || b.improvement(plot) == Some(def.improvement_on(b.terrain(plot)))
                    && !b.is_improvement_pillaged(plot)
            {
                add(k, 1);
            }
        }
    }
}

pub(crate) fn inventory(r: &CompiledRules, s: &GameState, p: &Player) -> [Supply; 64] {
    inventory_from(r, s, p, |_| true)
}

/// Copies attached to a city in the same proposal cannot also be sold
/// as independent shipments.
pub(crate) fn inventory_from(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    include: impl Fn(c6_core::CityId) -> bool,
) -> [Supply; 64] {
    gather(r, s, p, include, false)
}

pub(super) fn amenities(r: &CompiledRules, s: &GameState, p: &Player) -> [Supply; 64] {
    gather(
        r,
        s,
        p,
        |_| true,
        s.has_city_state_bonus(p.id, c6_rules::CityState::BuenosAires),
    )
}

fn gather(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    include: impl Fn(c6_core::CityId) -> bool,
    bonus: bool,
) -> [Supply; 64] {
    let mut supply = [Supply::default(); 64];
    domestic(r, s, p, include, bonus, |k, n| {
        supply[k.index()].domestic += n
    });
    if p.kind == PlayerKind::Major {
        for m in crate::modifiers::matching_modifiers(
            r,
            s,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::LuxuryImport,
            &crate::modifiers::EvalContext::for_player(p.id),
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
            let copies =
                i32::from(s.effective_envoys(p.id, id) >= 3 && s.suzerain(id) == Some(p.id))
                    + i32::from(copies_from(
                        s,
                        p,
                        minor,
                        c6_rules::GovernorPromotion::Affluence,
                    ));
            if copies > 0 {
                domestic(
                    r,
                    s,
                    minor,
                    |_| true,
                    false,
                    |k, n| supply[k.index()].imported += n * copies,
                );
            }
        }
    }
    supply
}

pub fn supply(r: &CompiledRules, s: &GameState, p: &Player, k: ResourceKind) -> Option<Supply> {
    if r.resources.get(k.index())?.class != ResourceClass::Luxury {
        return None;
    }
    inventory(r, s, p).get(k.index()).copied()
}
