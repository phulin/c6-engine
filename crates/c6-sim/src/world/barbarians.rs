//! Barbarian world mechanics. Tactical orders are issued by c6-ai.
mod clans;
pub(crate) use clans::refresh_conversion;
pub(crate) mod deals;
pub mod interaction;
pub(crate) use recruitment::reprisals;
mod placement;
pub(crate) mod raids;
pub use raids::rallied;
mod recruitment;
pub(crate) use placement::CampMap;
#[cfg(test)]
mod scenarios;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{BitMask128, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, barbarians::ResearchSharing};
use c6_state::{PlayerKind, WorldMut};
pub(crate) use recruitment::{activate, combat_loss};

/// TurnManager samples the era even for barbarians, before AI control
/// adopts free and shared research. Newly acquired knowledge affects
/// the next activation, including the target era saved for archaeology.
pub(crate) fn activate_research(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    crate::progression::activate_era(rules, w, actor);
    share_research(rules, w, actor);
}

/// XP2 Barbarian::Manager::AcquireTechsAndCivics, on first activation.
/// Only knowledge gained since the previous activation needs counting.
fn share_research(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(p) = w.state().players().get(actor) else {
        return;
    };
    let sharing = rules.barbarian_research;
    let mut techs = BitMask128(p.techs.0 | sharing.free_techs.0);
    let mut civics = BitMask128(p.civics.0 | sharing.free_civics.0);
    let majors = || {
        w.state()
            .players()
            .iter()
            .map(|(_, p)| p)
            .filter(|p| p.alive && p.kind == PlayerKind::Major)
    };
    let threshold = ResearchSharing::threshold(majors().count());
    let mut tech_count = [0u8; 128];
    let mut civic_count = [0u8; 128];
    for major in majors() {
        for i in BitMask128(major.techs.0 & !techs.0).iter_ones() {
            tech_count[i] += 1;
            if tech_count[i] as usize == threshold {
                techs.insert(i);
            }
        }
        for i in BitMask128(major.civics.0 & !civics.0).iter_ones() {
            civic_count[i] += 1;
            if civic_count[i] as usize == threshold {
                civics.insert(i);
            }
        }
    }
    let added_techs = BitMask128(techs.0 & !p.techs.0);
    let added_civics = BitMask128(civics.0 & !p.civics.0);
    if added_techs.is_empty() && added_civics.is_empty() {
        return;
    }
    {
        let mut p = w.player_mut(actor).unwrap();
        let mut grants: Vec<_> = added_techs.iter_ones().map(|i| &rules.techs[i]).collect();
        grants.sort_unstable_by_key(|t| t.collection_index);
        for grant in grants {
            p.grant_barbarian_tech(grant.kind);
            p.change_diplomatic_victory_points(i32::from(grant.victory_points));
        }
        // AcquireTechsAndCivics dispatches SetCivic after the last SetTech.
        // Governor titles are major-only. Influence and trade capacity are
        // granted even to recipients who cannot send envoys or traders.
        let mut grants: Vec<_> = added_civics.iter_ones().map(|i| &rules.civics[i]).collect();
        grants.sort_unstable_by_key(|c| c.collection_index);
        for grant in grants {
            p.insert_civic(grant.kind);
            crate::progression::civic_grants(&mut p, grant);
        }
    }
    // Direct SetTech / SetCivic grants keep research progress, but still
    // update formations and the resource layer on previously explored land.
    // No orders intervene and the movement flags only change to moved.
    if !added_techs.is_empty() {
        crate::movement::technology_updated(rules, w, actor);
    }
    for resource in &rules.resources {
        if (resource
            .reveal_tech
            .is_some_and(|k| added_techs.contains(k.index()))
            || resource
                .reveal_civic
                .is_some_and(|k| added_civics.contains(k.index())))
            && resource
                .reveal_tech
                .is_none_or(|k| techs.contains(k.index()))
            && resource
                .reveal_civic
                .is_none_or(|k| civics.contains(k.index()))
        {
            crate::visibility::reveal_resource(rules, w, actor, resource);
        }
    }
}

pub(crate) fn enter_camp(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    plot: PlotId,
    id: UnitId,
) -> bool {
    if world.state().clan_claim_counter().is_some() || !world.state().board().has_camp(plot) {
        return false;
    }
    let Some(unit) = crate::movement::activating_unit(rules, world.state(), id) else {
        return false;
    };
    disperse(rules, world, unit.owner, plot, Some(unit.id))
}

/// XP2 UnitActivateImprovement has separate unit and annexation paths.
/// Only a clearing unit earns the destruction moment and the inspiration.
pub(super) fn disperse(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: PlotId,
    unit: Option<UnitId>,
) -> bool {
    let Some(p) = world.state().players().get(actor) else {
        return false;
    };
    if p.kind == PlayerKind::Barbarian {
        return false;
    }
    let major = p.kind == PlayerKind::Major;
    let human = if major { p.human_difficulty } else { None };
    let clan_clear = world.state().clan_claim_counter().is_some() && unit.is_some();
    use crate::progression::{ages, boost_civic};
    let tribe = clan_clear
        .then(|| interaction::tribe(world.state(), plot))
        .flatten();
    if unit.is_none() {
        recruitment::transfer_camp(rules, world, plot);
    }
    if !world.remove_camp(rules, plot) {
        return false;
    }
    // The annexation path pays the unscaled amount.
    let mut gold = c6_rules::barbarians::dispersal_gold(human);
    if unit.is_some() {
        gold = i64::from(world.state().game_speed().adjust(gold as i32));
    }
    if !clan_clear && let Some(mut p) = world.player_mut(actor) {
        *p.gold_mut() += 100 * gold;
    }
    if major
        && let Some(kind) = unit
            .and_then(|id| world.state().units().get(id))
            .map(|u| u.kind)
    {
        gossip::notify(world, Gossip::CampCleared(kind), actor, None);
    }
    if !clan_clear {
        crate::traits::camp(rules, world, actor, plot, unit);
    }
    // OnImprovementDestroyedByUnit measures from the ship during a raid.
    if let Some(plot) = unit.and_then(|id| world.state().units().get(id).map(|u| u.plot)) {
        crate::diplomacy::quests::dispersed(rules, world, actor, plot);
        ages::record_with_rules(rules, world, actor, ages::Moment::Camp { plot });
        crate::progression::archaeology::remember(
            world,
            actor,
            plot,
            c6_state::archaeology::Source::Camp,
            None,
        );
        if let Some(civic) = rules.camp_inspiration {
            boost_civic(rules, world, actor, civic);
        }
    }
    if clan_clear && let Some(id) = unit {
        interaction::rewards(rules, world, actor, id, tribe);
        crate::traits::camp(rules, world, actor, plot, unit);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_rules::{Terrain, stock_rules};
    use c6_state::{Board, Delta, DeltaLog, GameState, Player};

    #[test]
    fn free_research_and_rounding_follow_the_standard_rules() {
        let (r, ids) = stock_rules();
        let free = r.barbarian_research;
        assert_eq!(free.free_techs.count(), 3);
        for t in [ids.sailing, ids.bronze_working, ids.shipbuilding] {
            assert!(free.free_techs.contains(t.index()));
        }
        assert!(free.free_civics.is_empty());
        for (majors, needed) in [1, 1, 1, 2, 2, 3, 3, 4, 4].into_iter().enumerate() {
            assert_eq!(ResearchSharing::threshold(majors), needed);
        }
    }

    #[test]
    fn direct_grants_refresh_only_new_reports_and_spent_formations() {
        use super::scenarios::{BARB, CAMP, setup};
        use c6_core::MovementPoints;
        let (r, i) = stock_rules();
        let mut state = setup();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let unit = crate::world::spawn_unit(r, &mut w, BARB, i.warrior, CAMP, None);
        w.edit_unit(unit, |u| {
            u.movement = MovementPoints::ZERO;
            u.has_moved = false;
        });
        w.set_resource(PlotId::new(1), i.iron);
        w.set_resource(PlotId::new(2), i.horses);
        w.set_resource(PlotId::new(3), i.iron);
        w.update_player_sight(BARB, |p, _, _| {
            for j in 1..=2 {
                p.discovered.insert(j);
                p.surveyed_without_resources.insert(j);
            }
        });
        share_research(r, &mut w, BARB);
        let p = w.state().players().get(BARB).unwrap();
        assert_eq!(p.remembered[1].resource, i.iron);
        assert!(!p.surveyed_without_resources.contains(1));
        assert!(p.surveyed_without_resources.contains(2));
        assert!(p.remembered[3].resource.is_none());
        let u = w.state().units().get(unit).unwrap();
        assert!(u.has_moved && u.movement.is_zero());

        let major = PlayerId::new(1);
        w.edit_unit(unit, |u| u.has_moved = false);
        w.player_mut(major).unwrap().insert_civic(i.c_foreign_trade);
        share_research(r, &mut w, BARB);
        assert!(!w.state().units().get(unit).unwrap().has_moved);
        w.player_mut(major).unwrap().insert_tech(i.animal_husbandry);
        share_research(r, &mut w, BARB);
        assert!(w.state().units().get(unit).unwrap().has_moved);
        let p = w.state().players().get(BARB).unwrap();
        assert_eq!(p.remembered[2].resource, i.horses);
        assert!(!p.visible.contains(2));
        assert!(!p.discovered.contains(3));
    }

    #[test]
    fn shared_modifiers_apply_once_without_spending_research() {
        use super::scenarios::{BARB, setup};
        let (r, _) = stock_rules();
        let mut state = setup();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let mut major = w.player_mut(PlayerId::new(1)).unwrap();
        let seasteads = r.techs.iter().find(|d| d.victory_points > 0).unwrap().kind;
        major.insert_tech(seasteads);
        for d in r
            .civics
            .iter()
            .filter(|d| d.victory_points > 0 || d.favor > 0)
        {
            major.insert_civic(d.kind);
        }
        for _ in 0..2 {
            share_research(r, &mut w, BARB);
            let p = w.state().players().get(BARB).unwrap();
            assert_eq!((p.diplomatic_victory_points, p.diplomatic_favor), (2, 50));
            assert_eq!((p.envoys_available, p.governor_titles), (3, 0));
            assert!(!p.policy_unlocked_this_turn);
        }
    }

    #[test]
    fn dead_majors_and_minors_do_not_supply_knowledge_and_adoption_is_permanent() {
        let (r, ids) = stock_rules();
        let mut state = GameState::new(
            1,
            1,
            100,
            Board::new(8, 8, false, Terrain::Grassland),
            r.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        let mut add = |kind| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                kind,
                64,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                ids.chiefdom,
            ))
        };
        let barb = add(PlayerKind::Barbarian);
        let a = add(PlayerKind::Major);
        let b = add(PlayerKind::Major);
        let c = add(PlayerKind::Major);
        let minor = add(PlayerKind::CityState);
        let dead = add(PlayerKind::Major);
        for id in [a, minor, dead] {
            let mut p = w.player_mut(id).unwrap();
            p.set_alive(id != dead);
            p.insert_tech(ids.writing);
            p.insert_civic(ids.c_foreign_trade);
            p.set_district_discounts(None);
        }
        share_research(r, &mut w, barb);
        let p = w.state().players().get(barb).unwrap();
        assert_eq!(p.techs, r.barbarian_research.free_techs);
        assert!(!p.has_civic(ids.c_foreign_trade));
        w.player_mut(c).unwrap().set_alive(false);
        share_research(r, &mut w, barb);
        let p = w.state().players().get(barb).unwrap();
        assert!(p.has_tech(ids.writing));
        assert!(p.has_civic(ids.c_foreign_trade));
        assert_eq!(p.trade_capacity, 1);
        assert!(!w.state().players().get(b).unwrap().has_tech(ids.writing));
        w.player_mut(c).unwrap().set_alive(true);
        assert_eq!(
            log.entries()
                .iter()
                .filter(|d| matches!(d,Delta::PlayerResearchChanged{player} if *player==barb))
                .count(),
            2
        );
        log.clear();
        share_research(r, &mut state.world_mut(&mut log), barb);
        assert!(log.entries().is_empty());
        assert!(state.players().get(barb).unwrap().has_tech(ids.writing));
    }
}
