//! Barbarian world mechanics. Tactical orders are issued by c6-ai.
use c6_core::{BitMask128, PlayerId};
use c6_rules::{CompiledRules, barbarians::ResearchSharing};
use c6_state::{PlayerKind, WorldMut};

/// XP2 Barbarian::Manager::AcquireTechsAndCivics, on first activation.
/// Only knowledge gained since the previous activation needs counting.
pub(crate) fn share_research(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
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
    if (techs, civics) != (p.techs, p.civics)
        && let Some(mut p) = w.player_mut(actor)
    {
        p.techs = techs;
        p.civics = civics;
    }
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
            p.alive = id != dead;
            p.techs.insert(ids.writing.index());
            p.civics.insert(ids.c_foreign_trade.index());
        }
        share_research(r, &mut w, barb);
        let p = w.state().players().get(barb).unwrap();
        assert_eq!(p.techs, r.barbarian_research.free_techs);
        assert!(!p.has_civic(ids.c_foreign_trade));
        w.player_mut(c).unwrap().alive = false;
        share_research(r, &mut w, barb);
        let p = w.state().players().get(barb).unwrap();
        assert!(p.has_tech(ids.writing));
        assert!(p.has_civic(ids.c_foreign_trade));
        assert!(!w.state().players().get(b).unwrap().has_tech(ids.writing));
        w.player_mut(c).unwrap().alive = true;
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
