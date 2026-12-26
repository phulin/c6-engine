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

fn domestic(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    include: impl Fn(c6_core::CityId) -> bool,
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
            if def.class != ResourceClass::Luxury || !player.sees_resource(def) {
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
    let mut supply = [Supply::default(); 64];
    domestic(r, s, p, include, |k, n| supply[k.index()].domestic += n);
    if p.kind == PlayerKind::Major {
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
            if s.effective_envoys(p.id, id) >= 3 && s.suzerain(id) == Some(p.id) {
                domestic(
                    r,
                    s,
                    minor,
                    |_| true,
                    |k, n| supply[k.index()].imported += n,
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
