//! XP2 player operations against a named outpost.
use super::{clans, interaction};
use crate::movement::{orders, placement};
use c6_core::{EntityId, MovementPoints, PlayerId, PlotId, TribeId, UnitId, UnitKind};
use c6_rules::{
    CompiledRules,
    barbarians::{ClanDeal, ClanKind, TribeKind},
};
use c6_state::{ClanTransaction, GameState, PlayerKind, WorldMut};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClanOffer {
    pub deal: ClanDeal,
    pub unit: Option<UnitKind>,
    pub gold: i32,
    pub cooldown: u32,
    pub affordable: bool,
    pub protection: u32,
}

pub(crate) struct Plan {
    actor: PlayerId,
    barb: PlayerId,
    tribe: TribeId,
    offer: ClanOffer,
    spawn: Option<PlotId>,
    captive: Option<UnitId>,
    interval: u32,
}

fn hire(
    r: &CompiledRules,
    s: &GameState,
    barb: PlayerId,
    id: TribeId,
    kind: ClanKind,
) -> Option<UnitKind> {
    let roles = kind.roles();
    let clan = s.tribes()[id.index()].clan?;
    let mut best = None;
    let mut score = (0, 0);
    // The claimant wins a strength tie even with fewer moves.
    for k in [roles[0], roles[5], roles[1]]
        .into_iter()
        .flatten()
        .filter_map(|tag| clans::live::best(r, s, barb, id, tag))
    {
        let u = r.unit(k);
        let rank = (u.melee.max(u.ranged), u.base_movement);
        if rank > score || rank.0 == score.0 && clan.claims.contains(k.index()) {
            best = Some(k);
            score = rank;
        }
    }
    best
}

fn members(s: &GameState, barb: PlayerId, tribe: TribeId) -> impl Iterator<Item = UnitId> + '_ {
    s.players()
        .get(barb)
        .unwrap()
        .units_in_slot_order()
        .filter(move |&id| s.units().get(id).is_some_and(|u| u.tribe == Some(tribe)))
}

fn plans(r: &CompiledRules, s: &GameState, actor: PlayerId, camp: PlotId) -> Option<Vec<Plan>> {
    s.clan_claim_counter()?;
    let id = interaction::tribe(s, camp)?;
    let t = &s.tribes()[id.index()];
    let TribeKind::Clan(kind) = t.name.kind else {
        return None;
    };
    let p = s.players().get(actor)?;
    if !t.alive
        || t.clan.is_none()
        || !p.alive
        || p.kind == PlayerKind::Barbarian
        || !p.discovered.contains(camp.index())
        || (!p.visible.contains(camp.index()) && !p.remembered[camp.index()].has_camp())
    {
        return None;
    }
    let (barb, _) = s
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)?;
    let b = s.board();
    let g = b.geometry();
    let city = p
        .cities_in_slot_order()
        .filter_map(|cid| s.cities().get(cid))
        .min_by_key(|c| (b.city_owner(camp) != Some(c.id), g.distance(camp, c.plot)))
        .map(|c| c.plot);
    let speed = s.game_speed();
    let mut out = Vec::new();
    let mut add = |deal: ClanDeal,
                   unit: Option<UnitKind>,
                   gold: i32,
                   spawn: Option<PlotId>,
                   captive: Option<UnitId>| {
        if gold < 0 {
            return;
        }
        let interval = deal.interval(kind, speed);
        let cooldown = t
            .transactions
            .iter()
            .rev()
            .find(|tx| {
                tx.player == actor
                    && std::mem::discriminant(&deal) == std::mem::discriminant(&tx.deal)
            })
            .map_or(0, |tx| {
                interval.saturating_sub(s.turn().saturating_sub(tx.turn))
            });
        let offer = ClanOffer {
            deal,
            unit,
            gold,
            cooldown,
            affordable: p.gold >= i64::from(gold) * 100,
            protection: t.protection(actor),
        };
        out.push(Plan {
            actor,
            barb,
            tribe: id,
            offer,
            spawn,
            captive,
            interval,
        });
    };
    // FixedPointT<8>(0.6f) truncates to 153 ticks before multiplication.
    let price = |k, scalar| crate::economy::current_unit_cost(r, s, actor, k) * 4 * scalar / 256;
    if let Some(center) = city
        && let Some(k) = hire(r, s, barb, id, kind)
    {
        let fresh = crate::world::fresh_unit(r, s, actor, k, center, None);
        let plot = g
            .city_plots(center)
            .filter(|&plot| {
                b.owner(plot) == Some(actor)
                    && !b.has_camp(plot)
                    && !s.units().iter().any(|(_, u)| u.plot == plot)
                    && placement::valid_at(r, s, &fresh, plot)
            })
            .min_by_key(|&plot| g.distance(plot, camp))
            .unwrap_or(center);
        if let Some(spawn) = if placement::valid_at(r, s, &fresh, plot) {
            Some(plot)
        } else {
            placement::alternate_for_member(r, s, &fresh, plot, &p.discovered, |_| false)
        } {
            add(ClanDeal::Hire, Some(k), price(k, 153), Some(spawn), None);
        }
    }
    add(
        ClanDeal::Bribe,
        None,
        kind.bribe(p.cities.len(), speed),
        None,
        None,
    );
    if let Some(center) = city
        && let Some(captive) = members(s, barb, id).find(|&uid| {
            let u = s.units().get(uid).unwrap();
            u.hp > 0 && !r.unit(u.kind).is_combat() && s.captured_from(uid) == Some(actor)
        })
    {
        let k = s.units().get(captive)?.kind;
        add(
            ClanDeal::Ransom,
            Some(k),
            price(k, 192),
            Some(center),
            Some(captive),
        );
    }
    for &(target, _) in &t.incite_targets {
        if target != actor
            && s.diplomacy().has_met(actor, target)
            && let Some(enemy) = s.players().get(target)
        {
            add(
                ClanDeal::Incite(target),
                None,
                kind.incite(enemy.cities.len(), speed),
                None,
                None,
            );
        }
    }
    Some(out)
}

pub fn clan_offers(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    camp: PlotId,
) -> Vec<ClanOffer> {
    plans(r, s, actor, camp)
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.offer)
        .collect()
}

pub(crate) fn prepare(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    camp: PlotId,
    deal: ClanDeal,
) -> Option<Plan> {
    plans(r, s, actor, camp)?
        .into_iter()
        .find(|p| p.offer.deal == deal && p.offer.cooldown == 0 && p.offer.affordable)
}

impl Plan {
    pub(crate) fn apply(self, r: &CompiledRules, w: &mut WorldMut<'_>) {
        let Self {
            actor,
            barb,
            tribe,
            offer,
            spawn,
            captive,
            interval,
        } = self;
        if let (Some(kind), Some(plot)) = (offer.unit, spawn) {
            let uid = crate::world::spawn_unit(r, w, actor, kind, plot, None);
            crate::progression::unit_created(r, w, uid);
            placement::finish_placement(r, w, uid);
            if let Some(old) = captive {
                w.edit_unit(uid, |u| {
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
                crate::lifecycle::destroy_unit(r, w, old);
            }
        }
        *w.player_mut(actor).unwrap().gold_mut() -= 100 * i64::from(offer.gold);
        let turn = w.state().turn();
        let valid = clans::eligible(r, w, barb, tribe);
        w.edit_tribe(tribe, |t| {
            t.transactions.push(ClanTransaction {
                player: actor,
                turn,
                deal: offer.deal,
                unit: offer.unit,
            });
            let clan = t.clan.as_mut().unwrap();
            clan.conversion_points = if valid {
                clan.conversion_points
                    .saturating_add_signed(offer.deal.conversion())
            } else {
                0
            };
            match offer.deal {
                ClanDeal::Bribe => {
                    if let Some(v) = t.bribes.iter_mut().find(|v| v.0 == actor) {
                        v.1 += interval
                    } else {
                        t.bribes.push((actor, interval))
                    }
                    if t.muster.is_some_and(|m| m.target.owner == actor)
                        || t.expedition
                            .as_ref()
                            .is_some_and(|e| e.target.owner == actor)
                    {
                        t.muster = None;
                        t.expedition = None;
                    }
                }
                ClanDeal::Incite(target) => t.rampage_target = Some(target),
                _ => {}
            }
        });
        if offer.deal == ClanDeal::Bribe {
            expel(r, w, barb, tribe, actor)
        }
    }
}

fn expel(r: &CompiledRules, w: &mut WorldMut<'_>, barb: PlayerId, tribe: TribeId, host: PlayerId) {
    for id in members(w.state(), barb, tribe).collect::<Vec<_>>() {
        let s = w.state();
        let Some(u) = s.units().get(id) else { continue };
        if s.board().owner(u.plot) != Some(host) {
            continue;
        }
        let seen = crate::visibility::units::placement_discoveries(r, s, w.pending_changes(), barb);
        if let Some(to) = placement::alternate_for_member(r, s, u, u.plot, &seen, |p| {
            s.board().owner(p) == Some(host)
        }) {
            placement::place_valid_prefix(r, w, id, to);
            orders::clear(w, id, true);
        }
    }
}

pub(crate) fn city_built(r: &CompiledRules, w: &mut WorldMut<'_>, owner: PlayerId) {
    let s = w.state();
    if s.clan_claim_counter().is_none() {
        return;
    }
    let Some((barb, _)) = s
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
    else {
        return;
    };
    for n in 0..s.tribes().len() {
        if w.state().tribes()[n].protection(owner) > 0 {
            expel(r, w, barb, TribeId::from_index(n), owner)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scenarios::{BARB, CAMP, setup};
    use super::*;
    use c6_rules::{barbarians::TribeName, stock_rules};

    #[test]
    fn bribe_timer_counts_activations_and_cooldown_counts_turns() {
        let mut s = setup();
        let mut log = c6_state::DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let r = stock_rules().0;
        let actor = PlayerId::new(1);
        w.set_clan_claim_counter(0);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Hills),
                    number: 5,
                },
            )
            .unwrap();
        *w.player_mut(actor).unwrap().gold_mut() = 50000;
        let bribe = |s: &GameState| prepare(r, s, actor, CAMP, ClanDeal::Bribe);
        w.set_turn(181);
        bribe(w.state()).unwrap().apply(r, &mut w);
        for elapsed in 1..=20 {
            clans::advance(r, &mut w, BARB, id);
            w.set_turn(181 + elapsed);
            assert_eq!(
                w.state().tribes()[id.index()].protection(actor),
                20 - elapsed
            );
            assert_eq!(bribe(w.state()).is_some(), elapsed == 20);
        }
        bribe(w.state()).unwrap().apply(r, &mut w);
        w.set_turn(221);
        bribe(w.state()).unwrap().apply(r, &mut w);
        assert_eq!(w.state().tribes()[id.index()].protection(actor), 40);
    }
}
