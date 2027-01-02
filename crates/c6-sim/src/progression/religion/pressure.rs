//! Founder-turn spread. City order matters because conversions take effect
//! immediately, including in cities owned by another player.
use super::{benefits::player_bonus, *};
use crate::state::City;
use c6_core::BitSet;
use c6_rules::Alliance;

pub(super) fn local_pressure(s: &GameState, city: &City, holy: CityId) -> i32 {
    let rules = s.rules();
    let base = if city.id == holy {
        4
    } else if has_holy_site(s, city.id) {
        if s.has_city_state_bonus(city.owner, c6_rules::CityState::Jerusalem) {
            4
        } else {
            2
        }
    } else {
        1
    };
    let player = player_bonus(s, city.owner, Channel::PressurePercent);
    let local = city.inherited_religion.pressure_percent
        + Evaluation::for_city(s, city.id).sum_i32(TargetKind::City, Channel::PressurePercent);
    let project = city
        .district_activity(rules)
        .map_or(0, |a| i32::from(a.religious_pressure_percent));
    // Only local pressure scales with speed. Trade pressure is added separately.
    s.game_speed()
        .inverse_q8(base * 256 * (100 + player + local + project) / 100)
}

pub(super) fn blocked(s: &GameState, city: &City, faith: ReligionId, founder: PlayerId) -> bool {
    if let Some(other) = city.majority_religion().filter(|&other| other != faith)
        && let Some(r) = s.religions().get(other)
        && s.diplomacy().get(founder, r.founder).alliance_kind == Some(Alliance::Religious)
    {
        return true;
    }
    !benefits::combat_pressure_allowed(s, city, faith)
}

// Each direction is a presence check. Overlapping routes with identical
// endpoints count once, and each bonus belongs to that route's origin player.
#[derive(Default, Clone, Copy)]
pub(super) struct TradePressure {
    outgoing: i32,
    returning: i32,
}

impl TradePressure {
    pub(super) fn include(&mut self, outgoing: bool, modifier: i32) {
        let (entry, base) = if outgoing {
            (&mut self.outgoing, 256)
        } else {
            (&mut self.returning, 128)
        };
        *entry = base + base * modifier / 100;
    }

    pub(super) fn total(self) -> i32 {
        self.outgoing + self.returning
    }
}

pub(super) fn route_pressure(
    s: &GameState,
    source: CityId,
    mut visit: impl FnMut(CityId, bool, i32),
) {
    for route in s.routes_at(source) {
        let (target, outgoing) = if route.origin == source {
            (route.destination, true)
        } else {
            (route.origin, false)
        };
        visit(
            target,
            outgoing,
            player_bonus(s, route.owner, Channel::TradePressurePercent),
        );
    }
}

pub(super) fn radius(s: &GameState, actor: PlayerId) -> u32 {
    PASSIVE_PRESSURE_RADIUS.saturating_add_signed(player_bonus(s, actor, Channel::PressureRange))
}

/// The city panel uses the source owner's range and religious alliance
/// bonus. SpreadMyReligion instead uses the founder's range and bypasses
/// this panel-only multiplier. Neither query predicts subsequent conversions.
pub fn city_pressure_q8(s: &GameState, from: CityId, to: CityId) -> Option<(ReligionId, i32)> {
    let source = s.cities().get(from)?;
    let target = s.cities().get(to)?;
    let faith = source.majority_religion()?;
    let religion = s.religions().get(faith)?;
    if from == to || blocked(s, target, faith, religion.founder) {
        return None;
    }
    let mut route = TradePressure::default();
    route_pressure(s, from, |dest, outgoing, modifier| {
        if dest == to {
            route.include(outgoing, modifier);
        }
    });
    let mut amount = route.total();
    if s.board().geometry().distance(source.plot, target.plot) <= radius(s, source.owner) {
        amount += local_pressure(s, source, religion.holy_city);
    }
    if s.ally_at_level(source.owner, Alliance::Religious, 3)
        .and_then(|id| s.players().get(id)?.religion)
        .is_some_and(|ally_religion| target.followers(ally_religion) == 0)
    {
        amount = amount * (256 + 20 * 256 / 100) / 256;
    }
    (amount > 0).then_some((faith, amount))
}

pub fn settle_pressure(w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    let Some(faith) = s.players().get(actor).and_then(|p| p.religion) else {
        return;
    };
    let Some(religion) = s.religions().get(faith) else {
        return;
    };
    let holy = religion.holy_city;
    let range = radius(s, actor);

    // Only the order is stable. Read the actual majority when visiting each city.
    let mut cities = Vec::with_capacity(s.cities().len());
    for (_, player) in s.players().iter() {
        cities.extend(player.cities_in_slot_order());
    }
    // Index by turn order so that a distant trade partner can convert
    // before a nearby city, and a later source sees its new majority.
    let mut rank = vec![0; s.cities().slot_count()];
    for (i, id) in cities.iter().enumerate() {
        rank[id.index()] = i;
    }
    let mut targets = BitSet::new(cities.len());
    let mut local = BitSet::new(cities.len());
    let mut trade = vec![TradePressure::default(); cities.len()];
    for &from in &cities {
        let s = w.state();
        let Some(source) = s.cities().get(from) else {
            continue;
        };
        if source.majority_religion() != Some(faith) {
            continue;
        }
        local.clear();
        if range <= crate::diplomacy::loyalty::LOYALTY_RADIUS + 1 {
            for link in &s.derived().neighbors[from.index()] {
                if u32::from(link.distance) <= range {
                    local.insert(rank[link.city.index()]);
                }
            }
        } else {
            // Itinerant Preachers reaches beyond the loyalty neighborhood.
            for (i, &id) in cities.iter().enumerate() {
                if s.board()
                    .geometry()
                    .distance(source.plot, s.cities().get(id).unwrap().plot)
                    <= range
                {
                    local.insert(i);
                }
            }
        }
        targets.clear();
        targets.union_with(&local);
        let mut routes = s.trade_routes().len();
        route_pressure(s, from, |dest, outgoing, modifier| {
            if dest == from {
                return;
            }
            let i = rank[dest.index()];
            targets.insert(i);
            trade[i].include(outgoing, modifier);
        });
        targets.remove(rank[from.index()]);
        let mut base = local_pressure(s, source, holy);
        for i in targets.iter_ones() {
            let to = cities[i];
            let s = w.state();
            // Losing a patron during conversion can cancel routes mid-pass.
            if routes != s.trade_routes().len() {
                routes = s.trade_routes().len();
                trade.fill(TradePressure::default());
                route_pressure(s, from, |dest, outgoing, modifier| {
                    let j = rank[dest.index()];
                    if j >= i && targets.contains(j) {
                        trade[j].include(outgoing, modifier);
                    }
                });
            }
            // Each partner is visited exactly once. Consume its contribution
            // here instead of clearing every city between sources.
            let amount =
                std::mem::take(&mut trade[i]).total() + if local.contains(i) { base } else { 0 };
            if amount > 0
                && let Some(target) = s.cities().get(to)
                && !blocked(s, target, faith, actor)
            {
                let minor = s
                    .players()
                    .get(target.owner)
                    .is_some_and(|p| p.kind == PlayerKind::CityState);
                let old = benefits::Majority::of(target);
                w.add_city_pressure_q8(to, faith, amount);
                old.changed(w, to);
                // An envoy earned here can grant or remove Jerusalem's
                // Holy Site multiplier before the very next destination.
                if minor {
                    let s = w.state();
                    base = local_pressure(s, s.cities().get(from).unwrap(), holy);
                }
            }
        }
    }
}
