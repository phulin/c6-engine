//! XP2 player operations against a named outpost.
use super::{clans, interaction};
use crate::WorldMut;
use crate::movement::{orders, placement};
use crate::state::{ClanTransaction, GameState, PlayerKind};
use c6_core::{EntityId, PlayerId, PlotId, TribeId, UnitId, UnitKind};
use c6_rules::barbarians::{ClanDeal, ClanKind, TribeKind};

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

fn hire(s: &GameState, barb: PlayerId, id: TribeId, kind: ClanKind) -> Option<UnitKind> {
    let r = s.rules();
    let roles = kind.roles();
    let clan = s.tribes()[id.index()].clan?;
    let mut best = None;
    let mut score = (0, 0);
    // The claimant wins a strength tie even with fewer moves.
    for k in [roles[0], roles[5], roles[1]]
        .into_iter()
        .flatten()
        .filter_map(|tag| clans::live::best(s, barb, id, tag))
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

fn plans(
    s: &GameState,
    actor: PlayerId,
    camp: PlotId,
    explicit: Option<PlayerId>,
) -> Option<Vec<Plan>> {
    let r = s.rules();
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
    let price = |k, scalar| crate::economy::current_unit_cost(s, actor, k) * 4 * scalar / 256;
    if let Some(center) = city
        && let Some(k) = hire(s, barb, id, kind)
    {
        let fresh = crate::world::fresh_unit(s, actor, k, center, None);
        let plot = g
            .city_plots(center)
            .filter(|&plot| {
                b.owner(plot) == Some(actor)
                    && !b.has_camp(plot)
                    && !s
                        .units_at(plot)
                        .any(|id| r.unit(s.units().get(id).unwrap().kind).on_primary_layer())
                    && placement::valid_at(s, &fresh, plot)
            })
            .min_by_key(|&plot| g.distance(plot, camp))
            .unwrap_or(center);
        let spawn = if placement::valid_at(s, &fresh, plot) {
            Some(plot)
        } else {
            placement::alternate_for_member(s, &fresh, plot, &p.discovered, |_| false)
        };
        add(ClanDeal::Hire, Some(k), price(k, 153), spawn, None);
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
    for target in explicit.into_iter().chain(
        t.incite_targets
            .iter()
            .filter(|_| explicit.is_none())
            .map(|t| t.0),
    ) {
        if target != actor
            && (explicit.is_some() || s.diplomacy().has_met(actor, target))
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

/// Economic::PayOffTribes checks the first active attack, then the first
/// raid. A queued report has no operation yet. The camp need not be visible.
pub fn defensive_bribe(s: &GameState, actor: PlayerId) -> Option<PlotId> {
    s.clan_claim_counter()?;
    [true, false].into_iter().find_map(|attack| {
        let tribe = s.tribes().iter().find(|t| {
            t.muster
                .map(|m| (m.assault, m.target.owner))
                .or_else(|| t.expedition.as_ref().map(|e| (e.assault, e.target.owner)))
                == Some((attack, actor))
        })?;
        prepare(s, actor, tribe.camp, ClanDeal::Bribe)?;
        Some(tribe.camp)
    })
}

pub fn clan_offers(s: &GameState, actor: PlayerId, camp: PlotId) -> Vec<ClanOffer> {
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
    plans(s, actor, camp, None)
        .unwrap_or_default()
        .into_iter()
        .map(|p| p.offer)
        .collect()
}

pub(crate) fn prepare(
    s: &GameState,
    actor: PlayerId,
    camp: PlotId,
    deal: ClanDeal,
) -> Option<Plan> {
    let explicit = match deal {
        ClanDeal::Incite(target) if target.is_some() => Some(target),
        _ => None,
    };
    // Automatic incitement selects the first met rival in stable weight order
    // before checking the price. No draw or search for a cheaper rival.
    plans(s, actor, camp, explicit)?
        .into_iter()
        .find(|p| {
            p.offer.deal == deal
                || (deal == ClanDeal::Incite(PlayerId::NONE)
                    && matches!(p.offer.deal, ClanDeal::Incite(_)))
        })
        .filter(|p| p.offer.cooldown == 0 && p.offer.affordable)
}

impl Plan {
    pub(crate) fn apply(self, w: &mut WorldMut<'_>) {
        let Self {
            actor,
            barb,
            tribe,
            offer,
            spawn,
            captive,
            interval,
        } = self;
        let payment = -100 * i64::from(offer.gold);
        if captive.is_some() {
            w.change_gold(actor, payment);
        }
        if let Some(kind) = offer.unit {
            // HireClan creates a roster entry before testing placement. A blocked
            // hire keeps its movement and still pays the cost and starts cooldown.
            let uid = if let Some(plot) = spawn {
                crate::world::spawn_unit(w, actor, kind, plot, None)
            } else {
                w.spawn_unplaced(crate::world::fresh_unit(
                    w.state(),
                    actor,
                    kind,
                    PlotId::NONE,
                    None,
                ))
            };
            crate::progression::unit_created(w, uid);
            if spawn.is_some() {
                placement::finish_placement(w, uid);
            }
            if let Some(old) = captive {
                crate::movement::finish_unit_moves(w, uid);
                crate::lifecycle::delete_unit(w, old);
            }
        }
        if captive.is_none() {
            w.change_gold(actor, payment);
        }
        let turn = w.state().turn();
        w.record_clan_transaction(
            tribe,
            ClanTransaction {
                player: actor,
                turn,
                deal: offer.deal,
                unit: offer.unit,
            },
            interval,
        );
        if offer.deal == ClanDeal::Bribe {
            expel(w, barb, tribe, actor)
        }
    }
}

fn expel(w: &mut WorldMut<'_>, barb: PlayerId, tribe: TribeId, host: PlayerId) {
    for id in members(w.state(), barb, tribe).collect::<Vec<_>>() {
        let s = w.state();
        let Some(u) = s.units().get(id) else { continue };
        if s.board().owner(u.plot) != Some(host) {
            continue;
        }
        let seen = &s.players().get(barb).unwrap().discovered;
        if let Some(to) = placement::alternate_for_member(s, u, u.plot, &seen, |p| {
            s.board().owner(p) == Some(host)
        }) {
            placement::place_valid_prefix(w, id, to);
            orders::clear(w, id, true);
        }
    }
}

pub(crate) fn city_built(w: &mut WorldMut<'_>, owner: PlayerId) {
    let Some(barb) = clans::refresh_conversion(w) else {
        return;
    };
    for n in 0..w.state().tribes().len() {
        if w.state().tribes()[n].protection(owner) > 0 {
            expel(w, barb, TribeId::from_index(n), owner)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::scenarios::{BARB, CAMP, setup};
    use super::*;
    use c6_rules::barbarians::TribeName;

    #[test]
    fn ransom_releases_the_captive_slot_before_the_barbarian_sweep() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let actor = PlayerId::new(1);
        w.set_active_player(actor);
        w.set_clan_claim_counter(0);
        let tribe = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Open),
                    number: 6,
                },
            )
            .unwrap();
        crate::lifecycle::create_city(&mut w, actor, None, PlotId::new(114), "Rome".into());
        w.set_gold(actor, 50000);
        let old = crate::world::spawn_unit(&mut w, BARB, UnitKind::Builder, CAMP, None);
        w.set_unit_tribe(old, Some(tribe));
        w.record_capture(old, actor);
        prepare(w.state(), actor, CAMP, ClanDeal::Ransom)
            .unwrap()
            .apply(&mut w);
        assert!(w.state().units().get(old).is_none());
        assert!(
            !w.state()
                .players()
                .get(BARB)
                .unwrap()
                .delayed_unit_types()
                .any(|k| k == UnitKind::Builder)
        );
        assert!(
            w.state().units().iter().any(|(_, u)| u.owner == actor
                && u.kind == UnitKind::Builder
                && u.movement.is_zero())
        );
    }

    #[test]
    fn blocked_hire_keeps_its_roster_slot_and_pays_the_clan() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let actor = PlayerId::new(1);
        w.set_active_player(actor);
        w.set_clan_claim_counter(0);
        let id = w
            .start_tribe(
                CAMP,
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Naval),
                    number: 6,
                },
            )
            .unwrap();
        // The only city is inland and there is no water on the board.
        w.grant_tech(BARB, c6_core::TechKind::Sailing);
        let center = PlotId::new(114);
        crate::lifecycle::create_city(&mut w, actor, None, center, "Rome".into());

        w.set_gold(actor, 50000);
        let hire = prepare(w.state(), actor, CAMP, ClanDeal::Hire).unwrap();
        assert!(hire.spawn.is_none());
        let cost = hire.offer.gold;
        hire.apply(&mut w);
        let p = w.state().players().get(actor).unwrap();
        assert_eq!(p.gold, 50000 - 100 * i64::from(cost));
        assert_eq!(p.units.len(), 1);
        let hired = p.units[0];
        assert!(w.state().units().get(hired).unwrap().plot.is_none());
        assert!(!w.state().units().get(hired).unwrap().movement.is_zero());
        assert!(!orders::ready_to_move(w.state(), actor, hired));
        assert!(!orders::can_move_to(w.state(), actor, hired, center));
        assert_eq!(
            w.state().tribes()[id.index()]
                .transactions
                .last()
                .unwrap()
                .deal,
            ClanDeal::Hire
        );
        assert!(prepare(w.state(), actor, CAMP, ClanDeal::Hire).is_none());
        crate::visibility::refresh_all(&mut w);
        let mut sim = crate::Simulator::from_scenario(s);
        sim.execute(actor, crate::Command::ForceEndTurn).unwrap();
        assert!(sim.state().units().get(hired).unwrap().plot.is_none());
    }

    #[test]
    fn bribe_timer_counts_activations_and_cooldown_counts_turns() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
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
        clans::refresh_conversion(&mut w);
        w.set_gold(actor, 50000);
        let bribe = |s: &GameState| prepare(s, actor, CAMP, ClanDeal::Bribe);
        w.set_turn(181);
        bribe(w.state()).unwrap().apply(&mut w);
        for elapsed in 1..=20 {
            clans::advance(&mut w, BARB, id);
            w.set_turn(181 + elapsed);
            assert_eq!(
                w.state().tribes()[id.index()].protection(actor),
                20 - elapsed
            );
            assert_eq!(bribe(w.state()).is_some(), elapsed == 20);
        }
        bribe(w.state()).unwrap().apply(&mut w);
        w.set_turn(221);
        bribe(w.state()).unwrap().apply(&mut w);
        assert_eq!(w.state().tribes()[id.index()].protection(actor), 40);
        let clan = w.state().tribes()[id.index()].clan.unwrap();
        assert_eq!((clan.conversion_points, clan.steal_cooldown), (-1, -1));
    }

    #[test]
    fn reused_site_directs_operations_and_adjacent_movement_to_original_tribe() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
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
        w.remove_camp(CAMP);
        w.set_turn(181);
        assert!(clan_offers(w.state(), actor, CAMP).is_empty());
        let bribe = |s: &GameState| prepare(s, actor, CAMP, ClanDeal::Bribe);
        w.set_treasury_precise(actor, 50 * 6400 - 25, 0);
        assert!(bribe(w.state()).is_none());
        w.set_treasury(actor, 10000, 0);
        w.set_plot_visible(actor, CAMP, false);
        w.remember_plot(
            actor,
            CAMP,
            crate::state::RememberedPlot {
                navigation: crate::state::RememberedPlot::BARBARIAN_CAMP,
                ..Default::default()
            },
        );
        assert!(
            clan_offers(w.state(), actor, CAMP)
                .iter()
                .any(|o| o.deal == ClanDeal::Bribe)
        );
        bribe(w.state()).unwrap().apply(&mut w);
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
        interaction::arrival(&mut w, actor, PlotId::new(104));
        w.set_turn(201);
        clans::advance(&mut w, BARB, first);
        bribe(w.state()).unwrap().apply(&mut w);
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
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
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
        w.set_clan_conversion_points(id, 112);
        w.remove_camp(CAMP);
        w.set_treasury(actor, 5000, 0);
        prepare(w.state(), actor, CAMP, ClanDeal::Bribe)
            .unwrap()
            .apply(&mut w);
        clans::convert(&mut w, BARB);
        let owner = w.state().city_at_plot(CAMP).unwrap().1.owner;
        assert_eq!(
            w.state().players().get(owner).unwrap().clan_origin,
            Some(id)
        );
        let t = &w.state().tribes()[id.index()];
        assert_eq!(t.clan.unwrap().conversion_points, -1);
        assert_eq!(t.protection(actor), 20);
    }

    #[test]
    fn a_stranded_survivor_does_not_cancel_a_retired_tribes_payment() {
        let mut s = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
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
        w.remove_camp(CAMP);
        let center = PlotId::new(114);
        let edge = PlotId::new(113);
        for n in 0..240 {
            let plot = PlotId::new(n);
            if plot != center && plot != edge {
                w.set_terrain(plot, c6_rules::Terrain::Mountain, false);
            }
        }
        crate::lifecycle::create_city(&mut w, actor, None, center, String::new());
        assert_eq!(w.state().board().owner(edge), Some(actor));
        let guard = crate::world::spawn_unit(&mut w, BARB, UnitKind::Warrior, edge, None);
        w.set_unit_tribe(guard, Some(id));
        w.set_treasury(actor, 10000, 0);
        prepare(w.state(), actor, CAMP, ClanDeal::Bribe)
            .unwrap()
            .apply(&mut w);
        assert_eq!(w.state().units().get(guard).unwrap().plot, edge);
        assert_eq!(w.state().players().get(actor).unwrap().gold, 0);
        assert_eq!(w.state().tribes()[id.index()].protection(actor), 20);
    }

    #[test]
    fn bribe_cancels_active_force_and_queues_a_returning_scout_without_erasing_sight() {
        use super::super::raids;
        for assault in [false, true] {
            let mut s = setup();
            let mut context = crate::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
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
                &mut w,
                actor,
                UnitId::NONE,
                plot,
                String::new(),
            );
            let target = crate::state::ScoutReport {
                city,
                plot,
                owner: actor,
                difficulty: Default::default(),
            };
            let scout =
                crate::world::spawn_unit(&mut w, BARB, UnitKind::Scout, PlotId::new(104), Some(id));
            w.set_tribe_boldness(id, w.state().tribes()[id.index()].name.raid_boldness());
            w.set_tribe_scout(id, scout);
            w.set_tribe_report(id, Some(target));
            w.add_tribe_incite_target(id, actor);
            w.set_treasury(actor, 50000, 0);
            assert_eq!(defensive_bribe(w.state(), actor), None);
            w.begin_tribe_muster(id, target, 180, assault);
            assert_eq!(defensive_bribe(w.state(), actor), Some(CAMP));
            prepare(w.state(), actor, CAMP, ClanDeal::Bribe)
                .unwrap()
                .apply(&mut w);
            let t = &w.state().tribes()[id.index()];
            assert!(t.muster.is_none());
            assert_eq!(defensive_bribe(w.state(), actor), None);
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
