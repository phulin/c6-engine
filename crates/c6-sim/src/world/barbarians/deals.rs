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
    if t.clan.is_none() || !p.alive || p.kind == PlayerKind::Barbarian {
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
    // Player operations take a plot index directly. Only enumerate offers
    // for a camp in the player's current or last observed map.
    let Some(p) = s.players().get(actor) else {
        return Vec::new();
    };
    if camp.index() >= s.board().plot_count() || !p.discovered.contains(camp.index()) {
        return Vec::new();
    }
    let known_camp = if p.visible.contains(camp.index()) {
        s.board().has_camp(camp)
    } else {
        p.remembered[camp.index()].has_camp()
    };
    if !known_camp {
        return Vec::new();
    }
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
    // A newly built city can invalidate conversion at a former camp
    // before another player pays there. Protection survives the change.
    for n in 0..s.tribes().len() {
        let id = TribeId::from_index(n);
        if w.state().tribes()[n]
            .clan
            .is_some_and(|c| c.conversion_points > 0)
            && !clans::eligible(r, w, barb, id)
        {
            w.edit_tribe(id, |t| t.clan.as_mut().unwrap().conversion_points = 0);
        }
    }
    for n in 0..w.state().tribes().len() {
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

    #[test]
    fn reused_site_directs_operations_and_adjacent_movement_to_original_tribe() {
        let r = stock_rules().0;
        let mut s = setup();
        let mut log = c6_state::DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let actor = PlayerId::new(1);
        w.set_clan_claim_counter(0);
        w.set_clan_seats(vec![(
            c6_rules::CityState::Hunza,
            c6_rules::Difficulty::Deity,
        )]);
        let first = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Hills),
                    number: 5,
                },
            )
            .unwrap();
        w.remove_camp(r, CAMP);
        w.set_turn(181);
        assert!(clan_offers(r, w.state(), actor, CAMP).is_empty());
        let bribe = |s: &GameState| prepare(r, s, actor, CAMP, ClanDeal::Bribe);
        w.set_treasury_precise(actor, 50 * 6400 - 25, 0);
        assert!(bribe(w.state()).is_none());
        w.set_treasury(actor, 10000, 0);
        w.update_player_sight(actor, |p, _, _| {
            p.visible.remove(CAMP.index());
        });
        w.remember_plot(
            actor,
            CAMP,
            c6_state::RememberedPlot {
                navigation: c6_state::RememberedPlot::BARBARIAN_CAMP,
                ..Default::default()
            },
        );
        assert!(
            clan_offers(r, w.state(), actor, CAMP)
                .iter()
                .any(|o| o.deal == ClanDeal::Bribe)
        );
        bribe(w.state()).unwrap().apply(r, &mut w);
        w.place_camp(CAMP, 182);
        let second = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Open),
                    number: 2,
                },
            )
            .unwrap();
        w.set_turn(182);
        assert!(bribe(w.state()).is_none());
        interaction::arrival(&mut w, actor, PlotId::new(104), &[]);
        w.set_turn(201);
        clans::advance(r, &mut w, BARB, first);
        bribe(w.state()).unwrap().apply(r, &mut w);
        let t = &w.state().tribes()[first.index()];
        assert_eq!(t.incite_targets, [(actor, 1)]);
        assert_eq!(t.protection(actor), 40);
        assert_eq!(t.clan.unwrap().conversion_points, 16);
        let replacement = &w.state().tribes()[second.index()];
        assert!(replacement.transactions.is_empty() && replacement.incite_targets.is_empty());
        assert_eq!(replacement.protection(actor), 0);
        assert_eq!(w.state().camps()[0].tribe, Some(second));
        assert_eq!(w.state().players().get(actor).unwrap().gold, 0);
    }

    #[test]
    fn bribe_after_dispersal_can_finish_conversion_on_an_open_site() {
        let (r, i) = stock_rules();
        let mut s = setup();
        let mut log = c6_state::DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let actor = PlayerId::new(1);
        w.set_clan_claim_counter(0);
        w.set_clan_seats(vec![(
            c6_rules::CityState::Hunza,
            c6_rules::Difficulty::Deity,
        )]);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Open),
                    number: 6,
                },
            )
            .unwrap();
        w.edit_tribe(id, |t| t.clan.as_mut().unwrap().conversion_points = 112);
        w.remove_camp(r, CAMP);
        w.set_treasury(actor, 5000, 0);
        prepare(r, w.state(), actor, CAMP, ClanDeal::Bribe)
            .unwrap()
            .apply(r, &mut w);
        clans::convert(r, i, &mut w, BARB);
        let owner = w.state().city_at_plot(CAMP).unwrap().1.owner;
        assert_eq!(
            w.state().players().get(owner).unwrap().clan_origin,
            Some(id)
        );
        let t = &w.state().tribes()[id.index()];
        assert_eq!(t.clan.unwrap().conversion_points, 0);
        assert_eq!(t.protection(actor), 20);
    }

    #[test]
    fn a_stranded_survivor_does_not_cancel_a_retired_tribes_payment() {
        let (r, i) = stock_rules();
        let mut s = setup();
        let mut log = c6_state::DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let actor = PlayerId::new(1);
        w.set_clan_claim_counter(0);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Open),
                    number: 6,
                },
            )
            .unwrap();
        w.remove_camp(r, CAMP);
        let center = PlotId::new(114);
        let edge = PlotId::new(113);
        for n in 0..240 {
            let plot = PlotId::new(n);
            if plot != center && plot != edge {
                w.set_terrain(plot, c6_rules::Terrain::Mountain, false);
            }
        }
        crate::lifecycle::create_city(r, i, &mut w, actor, None, center, String::new());
        assert_eq!(w.state().board().owner(edge), Some(actor));
        let guard = crate::world::spawn_unit(r, &mut w, BARB, i.warrior, edge, None);
        w.edit_unit(guard, |u| u.tribe = Some(id));
        w.set_treasury(actor, 10000, 0);
        prepare(r, w.state(), actor, CAMP, ClanDeal::Bribe)
            .unwrap()
            .apply(r, &mut w);
        assert_eq!(w.state().units().get(guard).unwrap().plot, edge);
        assert_eq!(w.state().players().get(actor).unwrap().gold, 0);
        assert_eq!(w.state().tribes()[id.index()].protection(actor), 20);
    }

    #[test]
    fn bribe_cancels_active_force_and_queues_a_returning_scout_without_erasing_sight() {
        use super::super::raids;
        let (r, i) = stock_rules();
        for assault in [false, true] {
            let mut s = setup();
            let mut log = c6_state::DeltaLog::new();
            let mut w = s.world_mut(&mut log);
            let actor = PlayerId::new(1);
            w.set_turn(181);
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
            let plot = PlotId::new(153);
            let city = crate::lifecycle::apply_found_city(
                r,
                i,
                &mut w,
                actor,
                UnitId::NONE,
                plot,
                String::new(),
            );
            let target = c6_state::ScoutReport {
                city,
                plot,
                owner: actor,
                difficulty: Default::default(),
            };
            let scout =
                crate::world::spawn_unit(r, &mut w, BARB, i.scout, PlotId::new(104), Some(id));
            w.edit_tribe(id, |t| {
                t.boldness = t.name.raid_boldness();
                t.scout = scout;
                t.report = Some(target);
                t.add_incite_target(actor);
                t.muster = Some(c6_state::Muster {
                    target,
                    started: 180,
                    assault,
                });
            });
            w.set_treasury(actor, 50000, 0);
            prepare(r, w.state(), actor, CAMP, ClanDeal::Bribe)
                .unwrap()
                .apply(r, &mut w);
            let t = &w.state().tribes()[id.index()];
            assert!(t.muster.is_none());
            assert_eq!(t.incite_targets, [(actor, 1)]);
            assert_eq!(raids::delivery(w.state(), BARB, scout), Some(id));
            raids::deliver(&mut w, id);
            let t = &w.state().tribes()[id.index()];
            assert!(t.muster.is_none());
            assert_eq!(t.delivered, [target]);
            // XP2 checks the bribe on the notice. The activation lookup
            // tests boldness and military handles, without repeating it.
            w.set_turn(182);
            raids::activate_queue(&mut w, id);
            let t = &w.state().tribes()[id.index()];
            assert!(t.protection(actor) > 0);
            assert_eq!(t.muster.unwrap().target, target);
        }
    }
}
