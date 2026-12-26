//! Scoped player edits. Record membership changes even on an early return.
//! Roster, identity and visibility have dedicated WorldMut operations.
use super::{Delta, DeltaLog, Player, PlayerId, WorldMut};
use c6_core::{BitMask64, BitMask128, BitMask192, GovernmentKind};
use std::ops::{Deref, DerefMut};

pub struct PlayerEdit<'a> {
    player: &'a mut Player,
    log: &'a mut DeltaLog,
    id: PlayerId,
    research: (BitMask128, BitMask128),
    government: (GovernmentKind, BitMask64),
    policies: BitMask192,
    ages: crate::AgeProgress,
    arsenal: crate::Arsenal,
    #[cfg(debug_assertions)]
    sight: (c6_core::BitSet, c6_core::BitSet),
    #[cfg(debug_assertions)]
    roster: (Vec<c6_core::UnitId>, Vec<c6_core::CityId>),
}

fn policies(p: &Player) -> BitMask192 {
    let mut bits = BitMask192::default();
    for card in &p.active_policies {
        bits.insert(card.index());
    }
    bits
}

impl WorldMut<'_> {
    pub fn player_mut(&mut self, id: PlayerId) -> Option<PlayerEdit<'_>> {
        let player = self.state.players.get_mut(id)?;
        self.deltas.push(Delta::PlayerChanged { player: id });
        Some(PlayerEdit {
            id,
            research: (player.techs, player.civics),
            government: (player.government, player.government_legacies),
            policies: policies(player),
            ages: player.ages,
            arsenal: player.arsenal,
            #[cfg(debug_assertions)]
            sight: (player.visible.clone(), player.discovered.clone()),
            #[cfg(debug_assertions)]
            roster: (player.units.clone(), player.cities.clone()),
            player,
            log: self.deltas,
        })
    }
}

impl Deref for PlayerEdit<'_> {
    type Target = Player;
    fn deref(&self) -> &Player {
        self.player
    }
}

impl DerefMut for PlayerEdit<'_> {
    fn deref_mut(&mut self) -> &mut Player {
        self.player
    }
}

impl Drop for PlayerEdit<'_> {
    fn drop(&mut self) {
        let p = &*self.player;
        debug_assert_eq!(p.id, self.id);
        #[cfg(debug_assertions)]
        {
            debug_assert_eq!(p.visible, self.sight.0, "use update_player_sight");
            debug_assert_eq!(p.discovered, self.sight.1, "use update_player_sight");
            debug_assert_eq!(p.units, self.roster.0, "use the WorldMut unit operations");
            debug_assert_eq!(p.cities, self.roster.1, "use the WorldMut city operations");
        }
        let player = self.id;
        if self.ages != p.ages {
            self.log.push(Delta::AgeChanged { player });
        }
        if self.arsenal != p.arsenal {
            self.log.push(Delta::ArsenalChanged { player });
        }
        if self.government != (p.government, p.government_legacies) || self.policies != policies(p)
        {
            self.log.push(Delta::PlayerPoliciesChanged { player });
        }
        if self.research != (p.techs, p.civics) {
            self.player.district_discounts = None;
            self.log.push(Delta::PlayerResearchChanged { player });
        }
    }
}
