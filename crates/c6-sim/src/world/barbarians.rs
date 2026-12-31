//! Barbarian world mechanics. Tactical orders are issued by c6-ai.
mod clans;
pub(crate) mod deals;
pub mod interaction;
pub use recruitment::ocean_coast;
pub(crate) use recruitment::reprisals;
mod placement;
pub(crate) mod raids;
pub use raids::rallied;
mod recruitment;
pub(crate) use placement::CampMap;
#[cfg(test)]
mod scenarios;
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::PlayerKind;
use c6_core::{BitMask128, PlayerId, PlotId, UnitId};
use c6_rules::barbarians::ResearchSharing;
pub(crate) use recruitment::{activate, combat_loss};

pub(crate) fn share_research(w: &mut WorldMut<'_>, actor: PlayerId) {
    let rules = w.rules();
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
        let mut grants: Vec<_> = added_techs.iter_ones().map(|i| &rules.techs[i]).collect();
        grants.sort_unstable_by_key(|t| t.collection_index);
        // Each SetTech runs the barbarian random fallback immediately.
        // Later grants change the candidates and camp placement uses the
        // same RNG stream. No controller round trip separates the grants.
        let mut choices = Vec::new();
        for grant in grants {
            w.grant_barbarian_tech(actor, grant.kind);
            let s = w.state();
            let p = s.players().get(actor).unwrap();
            choices.clear();
            choices.extend(rules.techs.iter().filter(|d| {
                let node = s.technology_node(d);
                node.available(p.techs, false)
                    && (d.era != c6_rules::Era::Future
                        || (s.research().is_some() && p.technology_revealed(d.kind, node)))
            }));
            choices.sort_unstable_by_key(|d| d.collection_index);
            if !choices.is_empty() {
                let tech = choices[w.draw_gameplay_index(choices.len())].kind;
                w.set_tech_queue(actor, &[tech]);
            } else if p.current_tech == Some(grant.kind) {
                w.set_tech_queue(actor, &[]);
            }
            w.react(actor, crate::runtime::Signal::TechnologyAdded(grant.kind));
            w.change_diplomatic_victory_points(actor, i32::from(grant.victory_points));
        }
        // AcquireTechsAndCivics dispatches SetCivic after the last SetTech.
        // Governor titles are major-only. Influence and trade capacity are
        // granted even to recipients who cannot send envoys or traders.
        let mut grants: Vec<_> = added_civics.iter_ones().map(|i| &rules.civics[i]).collect();
        grants.sort_unstable_by_key(|c| c.collection_index);
        for grant in grants {
            w.grant_civic(actor, grant.kind);
            w.react(actor, crate::runtime::Signal::CivicCompleted(grant.kind));
            w.increase_envoys(actor, u16::from(grant.envoy_grant));
            w.add_trade_capacity(actor, grant.trade_routes);
            w.change_diplomatic_victory_points(actor, i32::from(grant.victory_points));
            w.change_diplomatic_favor(actor, grant.favor);
        }
    }
    // Direct SetTech / SetCivic grants keep research progress, but still
    // update formations and the resource layer on previously explored land.
    // No orders intervene and the movement flags only change to moved.
    if !added_techs.is_empty() {
        crate::movement::technology_updated(w, actor);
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
            crate::visibility::reveal_resource(w, actor, resource);
        }
    }
}

pub(crate) fn enter_camp(world: &mut WorldMut<'_>, plot: PlotId, id: UnitId) -> bool {
    if world.state().clan_claim_counter().is_some() || !world.state().board().has_camp(plot) {
        return false;
    }
    let Some(unit) = crate::movement::activating_unit(world.state(), id) else {
        return false;
    };
    disperse(world, unit.owner, plot, Some(unit.id))
}

/// XP2 UnitActivateImprovement has separate unit and annexation paths.
/// Only a clearing unit earns the destruction moment and the inspiration.
pub(super) fn disperse(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: PlotId,
    unit: Option<UnitId>,
) -> bool {
    let rules = world.rules();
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
    // Modified goodies resolve while the camp is still present, before
    // dispersal gold or the destruction rewards.
    if !clan_clear
        && major
        && p.leader == Some(c6_rules::Leader::Gilgamesh)
        && world.board().has_camp(plot)
        && let Some(u) = unit.and_then(|id| world.state().units().get(id)).copied()
    {
        crate::movement::villages::activate(world, plot, actor, Some(u));
    }
    if unit.is_none() {
        recruitment::transfer_camp(world, plot);
    }
    if !world.remove_camp(plot) {
        return false;
    }
    // The annexation path pays the unscaled amount.
    let mut gold = c6_rules::barbarians::dispersal_gold(human);
    if unit.is_some() {
        gold = i64::from(world.state().game_speed().adjust(gold as i32));
    }
    if !clan_clear {
        world.change_gold(actor, 100 * gold);
    }
    if major
        && let Some(kind) = unit
            .and_then(|id| world.state().units().get(id))
            .map(|u| u.kind)
    {
        gossip::notify(world, Gossip::CampCleared(kind), actor, None);
    }
    if !clan_clear {
        crate::traits::camp(world, actor, plot, unit);
    }
    // OnImprovementDestroyedByUnit measures from the ship during a raid.
    if let Some(plot) = unit.and_then(|id| world.state().units().get(id).map(|u| u.plot)) {
        crate::diplomacy::quests::dispersed(world, actor, plot);
        ages::record(world, actor, ages::Moment::Camp { plot });
        crate::progression::archaeology::remember(
            world,
            actor,
            plot,
            crate::state::archaeology::Source::Camp,
            None,
        );
        if let Some(civic) = rules.camp_inspiration {
            boost_civic(world, actor, civic);
        }
    }
    if clan_clear && let Some(id) = unit {
        interaction::rewards(world, actor, id, tribe);
        crate::traits::camp(world, actor, plot, unit);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{Board, GameState};
    use c6_rules::{Terrain, stock_rules};

    #[test]
    fn free_research_and_rounding_follow_the_standard_rules() {
        let r = stock_rules();
        let free = r.barbarian_research;
        assert_eq!(free.free_techs.count(), 3);
        for t in [
            c6_core::TechKind::Sailing,
            c6_core::TechKind::BronzeWorking,
            c6_core::TechKind::Shipbuilding,
        ] {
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
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let unit = crate::world::spawn_unit(&mut w, BARB, c6_core::UnitKind::Warrior, CAMP, None);
        w.set_unit_movement(unit, MovementPoints::ZERO);
        w.set_unit_has_moved(unit, false);
        w.set_resource(PlotId::new(1), c6_core::ResourceKind::Iron);
        w.set_resource(PlotId::new(2), c6_core::ResourceKind::Horses);
        w.set_resource(PlotId::new(3), c6_core::ResourceKind::Iron);
        for j in 1..=2 {
            w.set_plot_discovered(BARB, c6_core::PlotId::new((j) as u32), true);
            w.set_resource_survey(BARB, c6_core::PlotId::new((j) as u32), true);
        }
        share_research(&mut w, BARB);
        let p = w.state().players().get(BARB).unwrap();
        assert_eq!(p.remembered[1].resource, c6_core::ResourceKind::Iron);
        assert!(!p.surveyed_without_resources.contains(1));
        assert!(p.surveyed_without_resources.contains(2));
        assert!(p.remembered[3].resource.is_none());
        let u = w.state().units().get(unit).unwrap();
        assert!(u.has_moved && u.movement.is_zero());

        let major = PlayerId::new(1);
        w.set_unit_has_moved(unit, false);
        w.grant_civic(major, c6_core::CivicKind::ForeignTrade);
        share_research(&mut w, BARB);
        assert!(!w.state().units().get(unit).unwrap().has_moved);
        w.grant_tech(major, c6_core::TechKind::AnimalHusbandry);
        share_research(&mut w, BARB);
        assert!(w.state().units().get(unit).unwrap().has_moved);
        let p = w.state().players().get(BARB).unwrap();
        assert_eq!(p.remembered[2].resource, c6_core::ResourceKind::Horses);
        assert!(!p.visible.contains(2));
        assert!(!p.discovered.contains(3));
    }

    #[test]
    fn shared_modifiers_apply_once_without_spending_research() {
        use super::scenarios::{BARB, setup};
        let r = stock_rules();
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let major = PlayerId::new(1);
        let seasteads = r.techs.iter().find(|d| d.victory_points > 0).unwrap().kind;
        w.grant_tech(major, seasteads);
        for d in r
            .civics
            .iter()
            .filter(|d| d.victory_points > 0 || d.favor > 0)
        {
            w.grant_civic(major, d.kind);
        }
        for _ in 0..2 {
            share_research(&mut w, BARB);
            let p = w.state().players().get(BARB).unwrap();
            assert_eq!((p.diplomatic_victory_points, p.diplomatic_favor), (2, 50));
            assert_eq!((p.envoys_available, p.governor_titles), (3, 0));
            assert!(!p.policy_unlocked_this_turn);
        }
    }

    #[test]
    fn dead_majors_and_minors_do_not_supply_knowledge_and_adoption_is_permanent() {
        let r = stock_rules();
        let mut state = GameState::new(
            Board::new(8, 8, false, Terrain::Grassland),
            crate::GameSettings {
                turn_limit: 100,
                content: r.content,
                ..Default::default()
            },
        );
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let mut add = |kind| w.add_player(String::new(), kind, c6_core::GovernmentKind::Chiefdom);
        let barb = add(PlayerKind::Barbarian);
        let a = add(PlayerKind::Major);
        let b = add(PlayerKind::Major);
        let c = add(PlayerKind::Major);
        let minor = add(PlayerKind::CityState);
        let dead = add(PlayerKind::Major);
        for id in [a, minor, dead] {
            w.set_alive(id, id != dead);
            w.grant_tech(id, c6_core::TechKind::Writing);
            w.grant_civic(id, c6_core::CivicKind::ForeignTrade);
            w.set_district_discounts(id, None);
        }
        share_research(&mut w, barb);
        let p = w.state().players().get(barb).unwrap();
        assert_eq!(p.techs, r.barbarian_research.free_techs);
        assert!(!p.has_civic(c6_core::CivicKind::ForeignTrade));
        w.set_alive(c, false);
        share_research(&mut w, barb);
        let p = w.state().players().get(barb).unwrap();
        assert!(p.has_tech(c6_core::TechKind::Writing));
        assert!(p.has_civic(c6_core::CivicKind::ForeignTrade));
        assert_eq!(p.trade_capacity, 1);
        assert!(
            !w.state()
                .players()
                .get(b)
                .unwrap()
                .has_tech(c6_core::TechKind::Writing)
        );
        w.set_alive(c, true);
        let before = state.players().get(barb).unwrap().techs;
        context.changes = Default::default();
        share_research(&mut state.world_mut(&mut context), barb);
        assert_eq!(state.players().get(barb).unwrap().techs, before);
        assert!(
            state
                .players()
                .get(barb)
                .unwrap()
                .has_tech(c6_core::TechKind::Writing)
        );
    }
}
