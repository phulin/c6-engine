//! Scoped player edits. Record membership changes even on an early return.
//! Roster, identity and visibility have dedicated WorldMut operations.
use super::{Delta, DeltaLog, Player, PlayerId, WorldMut};
use c6_core::{BitMask64, BitMask128, BitMask192, GovernmentKind};
use std::ops::{Deref, DerefMut};

pub struct PlayerEdit<'a> {
    player: &'a mut Player,
    log: &'a mut DeltaLog,
    id: PlayerId,
    cities: &'a c6_core::EntityStore<c6_core::CityId, crate::City>,
    ambassador: Option<(c6_core::CityId, i32)>,
    research: (BitMask128, BitMask128, BitMask64, u32, u32),
    government: (GovernmentKind, BitMask64),
    policies: BitMask192,
    ages: crate::AgeProgress,
    arsenal: crate::Arsenal,
    #[cfg(debug_assertions)]
    protected: u64,
}

#[cfg(debug_assertions)]
fn protected_fields(p: &Player) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hash = DefaultHasher::new();
    (&p.visible, &p.discovered, &p.units, &p.cities).hash(&mut hash);
    hash.finish()
}

fn policies(p: &Player) -> BitMask192 {
    let mut bits = BitMask192::default();
    for card in &p.active_policies {
        bits.insert(card.index());
    }
    bits
}

impl WorldMut<'_> {
    pub fn set_research(&mut self, tree: crate::research::Research) {
        self.state.research = Some(tree);
        self.deltas.push(Delta::ResearchTreeChanged);
    }

    pub fn retire_person(
        &mut self,
        owner: PlayerId,
        bonus: c6_rules::great_people::actions::Legacy,
    ) {
        self.player_mut(owner)
            .unwrap()
            .gp_bonuses
            .insert(bonus as usize);
        if bonus == c6_rules::great_people::actions::Legacy::OceanNavigation {
            self.deltas.push(Delta::SightChanged { owner });
        }
    }

    pub fn edit_great_people(
        &mut self,
        change: impl FnOnce(&mut crate::great_people::GreatPeople),
    ) {
        change(&mut self.state.great_people);
        self.deltas.push(Delta::GreatPeopleChanged);
    }

    pub fn change_person_points(
        &mut self,
        player: PlayerId,
        class: c6_rules::GreatPersonClass,
        delta: i32,
    ) -> bool {
        let Some(p) = self.state.players.get_mut(player) else {
            return false;
        };
        let balance = &mut p.gp_points[class as usize];
        let next = balance.saturating_add(delta).max(0);
        if *balance == next {
            return false;
        }
        let change = (next - *balance) / 100;
        *balance = next;
        if change > 0 && !self.state.congress().competitions.is_empty() {
            use c6_rules::{CompetitionKind as K, GreatPersonClass::*};
            if class != Prophet {
                self.score_competition(player, K::WorldsFair, change);
            }
            match class {
                Artist | Writer | Musician => {
                    self.score_competition(player, K::NobelLiterature, change)
                }
                Engineer | Merchant | Scientist => {
                    self.score_competition(player, K::NobelPhysics, change)
                }
                _ => {}
            }
        }
        self.deltas.push(Delta::GreatPeopleChanged);
        true
    }

    pub fn player_mut(&mut self, id: PlayerId) -> Option<PlayerEdit<'_>> {
        let player = self.state.players.get_mut(id)?;
        self.deltas.push(Delta::PlayerChanged { player: id });
        Some(PlayerEdit {
            id,
            cities: &self.state.cities,
            ambassador: player.ambassador(),
            research: (
                player.techs,
                player.civics,
                player.revealed_resources,
                player.repeated_techs,
                player.repeated_civics,
            ),
            government: (player.government, player.government_legacies),
            policies: policies(player),
            ages: player.ages,
            arsenal: player.arsenal,
            #[cfg(debug_assertions)]
            protected: protected_fields(player),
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
        debug_assert_eq!(
            protected_fields(p),
            self.protected,
            "use the WorldMut sight and roster operations"
        );
        let player = self.id;
        let post = p.ambassador();
        if self.ambassador != post {
            let mut previous = None;
            for (city, _) in [self.ambassador, post].into_iter().flatten() {
                if let Some(c) = self.cities.get(city)
                    && c.owner != player
                    && Some(c.owner) != previous
                {
                    self.log.push(Delta::DiplomacyChanged {
                        a: player,
                        b: c.owner,
                    });
                    previous = Some(c.owner);
                }
            }
        }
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
        if self.research
            != (
                p.techs,
                p.civics,
                p.revealed_resources,
                p.repeated_techs,
                p.repeated_civics,
            )
        {
            self.log.push(Delta::PlayerResearchChanged { player });
        }
    }
}
