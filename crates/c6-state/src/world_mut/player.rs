//! Explicit player writes. Read access can borrow the whole player, but
//! identity, rosters and sight never escape as mutable references.
use super::{Delta, DeltaLog, Player, PlayerId, WorldMut};
use crate::delta::ResearchCompletion;
use crate::governors::GovernorEvent;
use c6_core::{
    BeliefId, BitMask64, BitMask128, BitMask192, CityId, CivicKind, GovernmentKind, PlotId,
    PolicyKind, ReligionId, ResourceKind, TechKind,
};
use std::ops::Deref;

/// Player membership, identity and fog are read-only through this handle.
pub struct PlayerEdit<'a> {
    player: &'a mut Player,
    research_changed: bool,
    policies_changed: bool,
    log: &'a mut DeltaLog,
}

// XP2 pops a completed front, then skips every already owned successor.
// An off-front grant leaves the displayed path intact until then.
fn advance<K: Copy>(tail: &mut Vec<K>, known: impl Fn(K) -> bool) -> Option<K> {
    let next = tail.iter().position(|&k| !known(k));
    let front = next.map(|i| tail[i]);
    tail.drain(..next.map_or(tail.len(), |i| i + 1));
    front
}

impl WorldMut<'_> {
    pub fn report_resource_discovery(
        &mut self,
        player: PlayerId,
        plot: PlotId,
        resource: ResourceKind,
    ) {
        self.deltas.push(Delta::ResourceDiscovered {
            player,
            plot,
            resource,
        });
    }

    pub fn report_government(&mut self, player: PlayerId, event: crate::delta::GovernmentEvent) {
        self.deltas.push(Delta::Government { player, event });
    }

    /// Consume the newly completed research in grant order, including
    /// repeated Future items and boosts triggered in the other tree.
    pub fn take_research_completions(&mut self) -> impl Iterator<Item = ResearchCompletion> + '_ {
        self.take_progress().filter_map(|d| match d {
            Delta::ResearchCompleted(item) => Some(item),
            _ => None,
        })
    }

    /// Drain research and era awards together. A boost can score before
    /// completing an item that earns its own historic moment.
    pub fn take_progress(&mut self) -> impl Iterator<Item = Delta> + '_ {
        self.deltas.take_progress()
    }

    pub fn set_research(&mut self, tree: crate::research::Research) {
        self.state.research = Some(tree);
        self.deltas.push(Delta::ResearchTreeChanged);
    }

    pub fn retire_person(
        &mut self,
        owner: PlayerId,
        bonus: c6_rules::great_people::actions::Legacy,
    ) {
        self.state
            .players
            .get_mut(owner)
            .unwrap()
            .gp_bonuses
            .insert(bonus as usize);
        self.deltas.push(Delta::PlayerChanged { player: owner });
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
        self.change_person_points_precise(player, class, i64::from(delta) * 64)
    }

    /// Apply 1/6400-point units without rounding the balance or crediting a
    /// competition with the fractional carry from an earlier turn.
    pub fn change_person_points_precise(
        &mut self,
        player: PlayerId,
        class: c6_rules::GreatPersonClass,
        delta: i64,
    ) -> bool {
        let Some(p) = self.state.players.get_mut(player) else {
            return false;
        };
        let balance = &mut p.gp_points[class as usize];
        let fraction = &mut p.gp_fractions.balance[class as usize];
        let old = i64::from(*balance) * 64 + i64::from(*fraction);
        let next = old.saturating_add(delta).clamp(0, i64::from(i32::MAX) * 64);
        if old == next {
            return false;
        }
        let change = ((next - old) / 6400) as i32;
        *balance = (next / 64) as i32;
        *fraction = (next % 64) as u8;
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
            player,
            log: self.deltas,
            research_changed: false,
            policies_changed: false,
        })
    }
}

impl Player {
    /// Lifetime advances by this player. Transferring the host city has
    /// no effect on the count or on eligibility for successor projects.
    pub fn project_completions(&self, kind: c6_core::ProjectKind) -> u32 {
        self.project_counts.get(kind.index()).copied().unwrap_or(0)
    }
}

impl PlayerEdit<'_> {
    pub fn record_building_construction(&mut self) {
        self.player.buildings_constructed = self.player.buildings_constructed.wrapping_add(1);
    }

    pub fn record_project(&mut self, kind: c6_core::ProjectKind) {
        let i = kind.index();
        let counts = &mut self.player.project_counts;
        if i >= counts.len() {
            counts.resize(i + 1, 0);
        }
        counts[i] = counts[i].wrapping_add(1);
    }
}

impl Deref for PlayerEdit<'_> {
    type Target = Player;
    fn deref(&self) -> &Player {
        self.player
    }
}

impl WorldMut<'_> {
    /// Host cities can belong to distinct players. Publish both relationships
    /// on a move, just one for new envoy or import effects, and none for ordinary progress.
    fn change_posting(
        &mut self,
        player: PlayerId,
        change: impl FnOnce(&mut Player, &mut DeltaLog),
    ) -> bool {
        let Some(p) = self.state.players.get_mut(player) else {
            return false;
        };
        let posting = |p: &Player| {
            p.ambassador().map(|(city, multiplier)| {
                use c6_rules::GovernorPromotion::{Affluence, ForeignInvestor};
                let imports = p.governors.earned[c6_rules::GovernorKind::Amani as usize]
                    & (Affluence.bit() | ForeignInvestor.bit());
                (city, multiplier, imports)
            })
        };
        let citadel = |p: &Player| {
            let city = p.governor_assignments[c6_rules::GovernorKind::Moksha as usize];
            p.has_established_promotion(city, c6_rules::GovernorPromotion::CitadelOfGod)
                .then_some(city)
        };
        let logistics = |p: &Player| {
            let city = p.governor_assignments[c6_rules::GovernorKind::Magnus as usize];
            p.has_established_promotion(city, c6_rules::GovernorPromotion::SurplusLogistics)
                .then_some(city)
        };
        let growth = logistics(p);
        let protected = citadel(p);
        let before = posting(p);
        change(p, self.deltas);
        let after = posting(p);
        let lost_growth = growth.filter(|_| growth != logistics(p));
        // Detaching Citadel explicitly sets both ignore flags to false,
        // including any value copied by an earlier conquest.
        if let Some(city) = protected.filter(|_| protected != citadel(p))
            && self
                .state
                .cities
                .get(city)
                .is_some_and(|c| c.inherited_religion.protected)
        {
            self.edit_city(city, |c| c.inherited_religion.protected = false);
        }
        // AdjustCityGrowth adds +51 ticks on establishment and -52 on
        // removal. Only the uncancelled tick survives the live promotion.
        if let Some(city) = lost_growth {
            self.edit_city(city, |c| c.growth_rounding_q8 -= 1);
        }
        self.deltas.push(Delta::PlayerChanged { player });
        if before == after {
            return false;
        }
        let mut previous = None;
        for (city, ..) in [before, after].into_iter().flatten() {
            if let Some(c) = self.state.cities.get(city)
                && c.owner != player
                && previous != Some(c.owner)
            {
                self.deltas.push(Delta::DiplomacyChanged {
                    a: player,
                    b: c.owner,
                });
                previous = Some(c.owner);
            }
        }
        true
    }

    pub fn appoint_governor(&mut self, player: PlayerId, governor: c6_rules::GovernorKind) {
        self.change_posting(player, |p, log| p.appoint_governor(governor, log));
    }

    pub fn assign_governor(
        &mut self,
        player: PlayerId,
        governor: c6_rules::GovernorKind,
        city: CityId,
    ) {
        self.change_posting(player, |p, log| {
            p.appoint_governor(governor, log);
            p.unassign_governor(city, log);
            let previous = p.governor_assignments[governor as usize];
            if previous.is_some() {
                p.unassign_governor(previous, log);
            }
            p.governor_assignments[governor as usize] = city;
            if p.is_established(governor) {
                log.push(Delta::GovernorChanged {
                    player,
                    event: GovernorEvent::Established(governor, city),
                });
            }
            log.push(Delta::GovernorChanged {
                player,
                event: GovernorEvent::Assigned(governor, city),
            });
        });
    }

    pub fn promote_governor(&mut self, player: PlayerId, promotion: c6_rules::GovernorPromotion) {
        self.change_posting(player, |p, log| {
            p.governor_titles -= 1;
            log.push(Delta::GovernorChanged {
                player,
                event: GovernorEvent::Promoted(promotion),
            });
            p.governors.earned[promotion.governor() as usize] |= promotion.bit() | 1;
        });
    }

    pub fn edit_governors(
        &mut self,
        player: PlayerId,
        update: impl FnOnce(
            &mut crate::governors::Governors,
            &mut [CityId; c6_rules::GovernorKind::COUNT],
        ),
    ) {
        self.change_posting(player, |p, _| {
            update(&mut p.governors, &mut p.governor_assignments)
        });
    }
    pub fn unassign_governor(&mut self, player: PlayerId, city: CityId) {
        self.change_posting(player, |p, log| p.unassign_governor(city, log));
    }
    pub fn neutralize_governor(&mut self, player: PlayerId, city: CityId, turns: u8) {
        self.change_posting(player, |p, log| {
            if let Some(g) = p.governor_at(city) {
                p.unassign_governor(city, log);
                p.governors.neutralized[g as usize] = turns;
                log.push(Delta::GovernorChanged {
                    player,
                    event: GovernorEvent::Neutralized(g, turns),
                });
            }
        });
    }
    pub fn advance_governors(&mut self, player: PlayerId) -> bool {
        self.change_posting(player, Player::advance_governors)
    }
}

impl PlayerEdit<'_> {
    pub fn set_envoys_available(&mut self, count: u16) {
        if count > self.player.envoys_available {
            self.player.envoys_considered = false;
        }
        self.player.envoys_available = count;
    }

    pub fn set_governor_titles(&mut self, count: u8) {
        if self.player.kind != crate::PlayerKind::Major {
            return;
        }
        let count = if count > self.player.governor_titles {
            let spent: u8 = c6_rules::GovernorKind::ALL
                .into_iter()
                .map(|g| self.player.governor_title_count(g))
                .sum();
            count.min(c6_rules::GovernorKind::TITLE_LIMIT.saturating_sub(spent))
        } else {
            count
        };
        if count > self.player.governor_titles {
            self.log.push(Delta::GovernorChanged {
                player: self.player.id,
                event: GovernorEvent::TitlesGranted(count - self.player.governor_titles),
            });
            self.player.governors.considered = false;
        }
        self.player.governor_titles = count;
    }

    pub fn consider_governors(&mut self) {
        self.player.governors.considered = true;
    }

    /// Switching controller always removes the previous controller's handicap.
    pub fn set_human_difficulty(&mut self, difficulty: Option<c6_rules::Difficulty>) {
        self.player.computer_difficulty = None;
        self.player.human_difficulty = difficulty;
    }
    pub fn set_computer_difficulty(&mut self, difficulty: Option<c6_rules::Difficulty>) {
        self.player.human_difficulty = None;
        self.player.computer_difficulty = difficulty;
    }
    /// Losing or restoring a major can change the suzerain, imports and
    /// resource visibility of every minor at once.
    pub fn set_alive(&mut self, alive: bool) {
        if self.player.alive != alive {
            self.player.alive = alive;
            if !alive {
                self.player.research_reports.clear();
            }
            self.log.push(Delta::FullRebuild);
        }
    }

    fn research_changed(&mut self) {
        if !self.research_changed {
            self.log.push(Delta::PlayerResearchChanged {
                player: self.player.id,
            });
            self.research_changed = true;
        }
    }
    fn policies_changed(&mut self) {
        if !self.policies_changed {
            self.log.push(Delta::PlayerPoliciesChanged {
                player: self.player.id,
            });
            self.policies_changed = true;
        }
    }
    pub fn set_current_tech(&mut self, value: Option<TechKind>) {
        self.player.current_tech = value;
        self.player.queued_techs.clear();
    }

    pub fn set_tech_queue(&mut self, items: &[TechKind]) {
        let mut iter = items.iter().copied();
        self.set_current_tech(iter.next());
        self.player.queued_techs.extend(iter);
    }

    pub fn set_techs(&mut self, known: BitMask128) {
        if self.player.techs != known {
            self.player.techs = known;
            self.research_changed();
        }
    }
    pub fn set_current_civic(&mut self, value: Option<CivicKind>) {
        self.player.current_civic = value;
        self.player.queued_civics.clear();
    }

    pub fn set_civic_queue(&mut self, items: &[CivicKind]) {
        let mut iter = items.iter().copied();
        self.set_current_civic(iter.next());
        self.player.queued_civics.extend(iter);
    }

    pub fn set_civics(&mut self, known: BitMask128) {
        if self.player.civics != known {
            self.player.civics = known;
            self.research_changed();
        }
    }
    pub fn trigger_boost(&mut self, reward: c6_rules::boosts::Reward) -> bool {
        use c6_rules::boosts::Reward::*;
        let changed = match reward {
            Eureka(t) => self.player.tech_boosts.insert(t.index()),
            Inspiration(c) => self.player.civic_boosts.insert(c.index()),
        };
        if changed {
            // TriggerBoost reports AsInt before a quest, dedication or
            // chained completion can change the account.
            let progress = match reward {
                Eureka(t) => self.player.tech_progress[t.index()],
                Inspiration(c) => self.player.civic_progress[c.index()],
            };
            self.log.push(Delta::ResearchBoosted {
                player: self.player.id,
                reward,
                progress_before: progress.div_euclid(100),
            });
        }
        changed
    }

    /// Barbarian::Manager calls SetTech directly. Each OnTechAdded listener
    /// sees the tree after that grant, before the next definition is visited.
    pub fn grant_barbarian_tech(&mut self, tech: TechKind) {
        assert_eq!(self.kind, crate::PlayerKind::Barbarian);
        if self.insert_tech(tech) {
            self.player.research_reports.push(crate::research::Report {
                completion: ResearchCompletion::Technology {
                    player: self.player.id,
                    tech,
                },
                known: self.player.techs,
            });
        }
    }

    pub fn clear_research_reports(&mut self) {
        self.player.research_reports.clear();
    }

    fn report_completion(&mut self, item: ResearchCompletion) {
        if self.alive
            && matches!(
                self.kind,
                crate::PlayerKind::CityState | crate::PlayerKind::FreeCities
            )
        {
            let known = match item {
                ResearchCompletion::Technology { .. } => self.techs,
                ResearchCompletion::Civic { .. } => self.civics,
            };
            self.player.research_reports.push(crate::research::Report {
                completion: item,
                known,
            });
        }
        self.log.push(Delta::ResearchCompleted(item));
    }

    /// A completion is distinct from setting known research during setup.
    pub fn complete_tech(&mut self, kind: TechKind) {
        self.insert_tech(kind);
        if self.current_tech == Some(kind) {
            let known = self.techs;
            self.player.current_tech = advance(&mut self.player.queued_techs, |item| {
                known.contains(item.index())
            });
        }
        self.report_completion(ResearchCompletion::Technology {
            player: self.player.id,
            tech: kind,
        });
    }
    pub fn complete_civic(&mut self, kind: CivicKind) {
        self.insert_civic(kind);
        if self.current_civic == Some(kind) {
            let known = self.civics;
            self.player.current_civic = advance(&mut self.player.queued_civics, |item| {
                known.contains(item.index())
            });
        }
        self.report_completion(ResearchCompletion::Civic {
            player: self.player.id,
            civic: kind,
        });
    }

    pub fn insert_tech(&mut self, kind: TechKind) -> bool {
        let index = kind.index();
        let changed = self.player.techs.insert(index);
        if changed {
            self.research_changed();
        }
        changed
    }
    pub fn insert_civic(&mut self, kind: CivicKind) -> bool {
        let index = kind.index();
        let changed = self.player.civics.insert(index);
        if changed {
            self.research_changed();
        }
        changed
    }
    pub fn remove_civic(&mut self, kind: CivicKind) -> bool {
        let index = kind.index();
        let changed = self.player.civics.remove(index);
        if changed {
            self.research_changed();
        }
        changed
    }
    /// Resources::ChangeReservedResourceAmount operates on the seat's
    /// aggregate and clamps releases at zero, even across different cities.
    pub fn change_reserved_resource(&mut self, kind: ResourceKind, delta: i32) {
        let holds = &mut self.player.strategic_reservations;
        if let Some(index) = holds.iter().position(|(k, _)| *k == kind) {
            let amount = holds[index].1.saturating_add(delta);
            if amount <= 0 {
                holds.swap_remove(index);
            } else {
                holds[index].1 = amount;
            }
        } else if delta > 0 {
            holds.push((kind, delta));
        }
    }

    pub fn insert_revealed_resource(&mut self, kind: ResourceKind) -> bool {
        let index = kind.index();
        let changed = self.player.revealed_resources.insert(index);
        if changed {
            self.research_changed();
        }
        changed
    }
    /// The permanent player requirements grant one title for the district
    /// and one per distinct Government Plaza building.
    pub fn grant_plaza_title(&mut self, building: Option<c6_core::BuildingKind>) {
        let grants = &mut self.player.governors;
        let first = match building {
            None => !std::mem::replace(&mut grants.plaza_title, true),
            Some(kind) => grants.building_titles.insert(kind.index()),
        };
        if first {
            self.set_governor_titles(self.player.governor_titles.saturating_add(1));
        }
    }
    pub fn remove_government_legacy(&mut self, kind: GovernmentKind) -> bool {
        let changed = self.player.government_legacies.remove(kind.index());
        if changed {
            self.policies_changed();
        }
        changed
    }
    pub fn insert_government_legacy(&mut self, kind: GovernmentKind) -> bool {
        let index = kind.index();
        let changed = self.player.government_legacies.insert(index);
        if changed {
            self.policies_changed();
        }
        changed
    }
    pub fn attach_nalanda_reward(&mut self) {
        if self.player.nalanda_reward == crate::NalandaReward::Unavailable {
            self.player.nalanda_reward = crate::NalandaReward::Attached;
        }
    }
    pub fn claim_nalanda_technology(&mut self) -> bool {
        if self.player.nalanda_reward != crate::NalandaReward::Attached {
            return false;
        }
        self.player.nalanda_reward = crate::NalandaReward::Granted;
        true
    }
    pub fn repeat_tech(&mut self) {
        self.player.repeated_techs += 1;
        self.research_changed();
    }
    pub fn repeat_civic(&mut self) {
        self.player.repeated_civics += 1;
        self.research_changed();
    }
    pub fn retain_specialty_requirement(
        &mut self,
        city: CityId,
        source: c6_rules::ModifierSource,
        threshold: u8,
    ) {
        if !self
            .player
            .retained_specialty_requirement(city, source, threshold)
        {
            self.player
                .transferred_specialties
                .push((city, source, threshold));
            self.policies_changed();
        }
    }

    pub fn set_policy_adjacency(&mut self, city: CityId, card: PolicyKind, value: Option<i32>) {
        if self.player.policy_adjacency(city, card) == value {
            return;
        }
        let entries = &mut self.player.policy_adjacencies;
        entries.retain(|&(c, k, _)| c != city || k != card);
        if let Some(n) = value {
            entries.push((city, card, n));
        }
        self.policies_changed();
    }

    fn detach_specialty_policies(&mut self, keep: impl Fn(PolicyKind) -> bool) {
        self.player
            .policy_adjacencies
            .retain(|&(_, card, _)| keep(card));
        self.player.transferred_specialties.retain(|&(_, source, _)| {
            !matches!(source, c6_rules::ModifierSource::Policy(card) if !keep(card))
        });
    }

    pub fn set_government(&mut self, gov: GovernmentKind) {
        if self.player.government != gov {
            self.player
                .transferred_specialties
                .retain(|&(_, source, _)| {
                    !matches!(source, c6_rules::ModifierSource::Government(_))
                });
            self.player.government = gov;
            if gov.is_some() {
                self.player.governments_used.insert(gov.index());
            }
            self.policies_changed();
        }
    }
    pub fn change_government(
        &mut self,
        gov: GovernmentKind,
        turn: u32,
        pending: Option<crate::Anarchy>,
    ) {
        self.set_government(gov);
        self.detach_specialty_policies(|_| false);
        self.player.government_changed_on = Some(turn);
        self.player.anarchy = pending;
        self.player.active_policies.clear();
        self.player.restored_policies.clear();
        self.player.policy_positions.clear();
        self.player.government_review = crate::GovernmentReview::Considered;
        self.player.last_policy_change = None;
        self.player.policy_unlocked_this_turn = gov.is_some();
        self.policies_changed();
    }

    pub fn remember_government(&mut self, tier: u8, gov: GovernmentKind) {
        if let Some(i) = tier.checked_sub(1)
            && let Some(last) = self.player.last_governments.get_mut(usize::from(i))
        {
            *last = gov;
            self.policies_changed();
        }
    }
    pub fn set_government_review(&mut self, value: crate::GovernmentReview) {
        self.player.government_review = value;
    }
    pub fn remove_policy(&mut self, i: usize) {
        let removed = self.player.active_policies.remove(i);
        self.player.restored_policies.retain(|&k| k != removed);
        self.detach_specialty_policies(|k| k != removed);
        if !self.player.policy_positions.is_empty() {
            self.player.policy_positions.remove(i);
        }
        self.policies_changed();
    }
    /// SlotPolicy records a first enactment. Rebuilding slots after a
    /// government or wonder change only restores previous placements.
    pub fn enact_policy(&mut self, policy: PolicyKind) {
        if self.player.enacted_policies.insert(policy.index()) {
            self.policies_changed();
        }
    }
    pub fn set_additional_policy_slots(&mut self, slots: Vec<c6_rules::PolicySlotKind>) {
        if self.player.additional_policy_slots != slots {
            self.player.additional_policy_slots = slots;
            self.policies_changed();
        }
    }

    /// BuildSlots follows a full retraction and does not enact any card.
    pub fn restore_policy_slots(&mut self, assignments: &[crate::PolicyPlacement]) {
        self.set_policy_slots(&[]);
        self.set_policy_slots(assignments);
        self.player
            .restored_policies
            .clone_from(&self.player.active_policies);
    }

    pub fn set_policy_slots(&mut self, assignments: &[crate::PolicyPlacement]) {
        // Clearing a slot retracts its card, even when it moves to another slot.
        let cards = &self.player.active_policies;
        let positions = &self.player.policy_positions;
        let unchanged = |card| {
            let old = cards
                .iter()
                .position(|&k| k == card)
                .and_then(|i| positions.get(i));
            assignments
                .iter()
                .any(|a| a.policy == card && old.is_none_or(|&pos| pos == a.position))
        };
        self.player
            .restored_policies
            .retain(|&card| unchanged(card));
        self.player
            .policy_adjacencies
            .retain(|&(_, card, _)| unchanged(card));
        self.player.transferred_specialties.retain(|&(_, source, _)| {
            !matches!(source, c6_rules::ModifierSource::Policy(card) if !unchanged(card))
        });
        self.policies_changed();
        self.player.active_policies.clear();
        self.player.policy_positions.clear();
        for a in assignments {
            self.player.active_policies.push(a.policy);
            self.player.policy_positions.push(a.position);
        }
    }
    /// Unpositioned scenario grants use automatic placement on the next rebuild.
    pub fn active_policies_mut(&mut self) -> &mut Vec<PolicyKind> {
        self.detach_specialty_policies(|_| false);
        self.player.policy_positions.clear();
        self.player.restored_policies.clear();
        self.policies_changed();
        &mut self.player.active_policies
    }
    pub fn record_unit_production_rounding(&mut self, kind: c6_core::UnitKind, delta: i32) {
        let rows = &mut self.player.unit_production_rounding;
        match rows.binary_search_by_key(&kind, |row| row.0) {
            Ok(i) => rows[i].1 += delta,
            Err(i) => rows.insert(i, (kind, delta)),
        }
        self.policies_changed();
    }

    pub fn record_training(&mut self, kind: c6_core::UnitKind) {
        if let Some(count) = self.player.unit_counts.get_mut(kind.index()) {
            *count = count.saturating_add(1);
        }
    }

    pub fn ages_mut(&mut self) -> &mut crate::AgeProgress {
        self.log.push(Delta::AgeChanged {
            player: self.player.id,
        });
        &mut self.player.ages
    }
    pub fn arsenal_mut(&mut self) -> &mut crate::Arsenal {
        self.log.push(Delta::ArsenalChanged {
            player: self.player.id,
        });
        &mut self.player.arsenal
    }
}

impl PlayerEdit<'_> {
    /// XP2 applies each whole-point award or penalty to the same tracked
    /// value. Only team progress reporting uses a minimum of zero.
    pub fn change_diplomatic_victory_points(&mut self, amount: i32) {
        self.set_diplomatic_victory_points(self.diplomatic_victory_points + amount);
    }

    /// Apply one Congress transaction. Even when spending exceeds the
    /// balance the next credit counts in full toward gross receipts.
    pub fn change_diplomatic_favor(&mut self, amount: i32) {
        let p = &mut self.player;
        p.diplomatic_favor = p.diplomatic_favor.wrapping_add(amount).max(0);
        p.lifetime_favor_received = p.lifetime_favor_received.wrapping_add(amount.max(0));
    }

    /// Stats samples the balance once per activation. Nobel Peace uses
    /// the signed interval change, while lifetime gains exclude losses.
    pub fn record_favor_at_activation(&mut self) {
        let p = &mut self.player;
        p.new_favor = p.diplomatic_favor - p.favor_at_activation;
        p.favor_at_activation = p.diplomatic_favor;
        p.lifetime_favor_gained = p.lifetime_favor_gained.wrapping_add(p.new_favor.max(0));
    }

    pub fn save_score(&mut self, turn: u32, score: i32) {
        self.player.score_turn = Some(turn);
        self.player.score = score;
    }
}

// Plain fields use the PlayerChanged delta recorded at entry. Only expose
// operations needed by callers, leaving identity and memberships read-only.
macro_rules! player_fields {
    (set { $( $setter:ident: $field:ident: $ty:ty, )* }
     edit { $( $editor:ident: $part:ident: $kind:ty, )* }) => {
        impl PlayerEdit<'_> {
            $(
                pub fn $setter(&mut self, value: $ty) {
                    self.player.$field = value;
                }
            )*
            $(
                pub fn $editor(&mut self) -> &mut $kind {
                    &mut self.player.$part
                }
            )*
        }
    };
}
player_fields! {
    set {

        set_surprise_war_turn: surprise_war_turn: Option<u32>,
        set_war_received_turn: war_received_turn: Option<u32>,
        set_barbarians_killed: barbarians_killed: u16,
        set_city_liberated_turn: city_liberated_turn: Option<u32>,
        set_city_captured_turn: city_captured_turn: Option<u32>,
        set_emergencies_joined: emergencies_joined: u32,
        set_city_state: city_state: Option<c6_rules::CityState>,
        set_diplomatic_favor: diplomatic_favor: i32,
        set_diplomatic_victory_points: diplomatic_victory_points: i32,
        set_district_discounts: district_discounts: Option<BitMask64>,
        set_envoys_considered: envoys_considered: bool,
        set_era: era: c6_rules::Era,
        set_gp_fractions: gp_fractions: crate::great_people::Fractions,
        set_gp_earned: gp_earned: [i32; c6_rules::GreatPersonClass::COUNT],
        set_military_strength: military_strength: i32,
        set_air_military_strength: air_military_strength: i32,
        set_naval_military_strength: naval_military_strength: i32,
        set_gold_spent_levying: gold_spent_levying: i32,
        set_highest_bombard_strength: highest_bombard_strength: i16,
        set_land_military_strength: land_military_strength: i32,
        set_military_strength_without_gold: military_strength_without_gold: i32,
        set_highest_melee_strength: highest_melee_strength: i16,
        set_highest_ranged_strength: highest_ranged_strength: i16,
        set_founding_grants: founding_grants: c6_rules::FoundingGrants,
        set_improvements_built: improvements_built: u16,
        set_influence_points: influence_points: i32,
        set_launched_inquisition: launched_inquisition: bool,
        set_leader: leader: Option<c6_rules::Leader>,
        set_liberation_war_turn: liberation_war_turn: Option<u32>,
        set_pantheon: pantheon: Option<BeliefId>,
        set_last_policy_change: last_policy_change: Option<u32>,
        set_policy_unlocked_this_turn: policy_unlocked_this_turn: bool,
        set_religion_progress: religion_progress: crate::ReligionProgress,
        set_religion: religion: Option<ReligionId>,
        set_shortages: shortages: BitMask64,
        set_start_plot: start_plot: Option<PlotId>,
        set_territorial_war_turn: territorial_war_turn: Option<u32>,
        set_trade_capacity: trade_capacity: u8,
    }
    edit {
        civic_boosts_mut: civic_boosts: BitMask128,
        civic_progress_mut: civic_progress: Vec<i32>,
        competition_rewards_mut: competition_rewards: crate::congress::CompetitionRewards,
        cumulative_tourism_mut: cumulative_tourism: Vec<i64>,
        faith_mut: faith: i64,
        luxury_allocations_mut: luxury_allocations: Vec<(c6_core::CityId, ResourceKind)>,
        allocation_resources_mut: allocation_resources: Vec<crate::entities::AllocationResource>,
        free_luxuries_mut: free_luxuries: Vec<(c6_core::ResourceKind, u8)>,
        gold_mut: gold: i64,
        gp_earned_mut: gp_earned: [i32; c6_rules::GreatPersonClass::COUNT],
        influence_points_mut: influence_points: i32,
        extracted_resources_mut: extracted_resources: Vec<(ResourceKind, i32)>,
        unit_demand_mut: unit_demand: Vec<(ResourceKind, i32)>,
        power_fuel_mut: power_fuel: Vec<(ResourceKind, i32)>,
        primary_regions_mut: primary_regions: Vec<u16>,
        promotion_history_mut: promotion_history: Vec<(c6_core::PromotionKind, u32)>,
        revived_players_mut: revived_players: BitMask64,
        space_mut: space: crate::entities::SpaceProgress,
        strategic_stock_mut: strategic_stock: Vec<i32>,
        tech_boosts_mut: tech_boosts: BitMask128,
        tech_progress_mut: tech_progress: Vec<i32>,
        wonders_lost_plots_mut: wonders_lost_plots: Vec<PlotId>,
        training_reports_mut: training_reports: Vec<(CityId, c6_core::UnitKind, c6_core::UnitId)>,
        trading_post_reports_mut: trading_post_reports: Vec<(CityId, PlotId)>,
        tourism_mut: tourism: crate::entities::TourismProgress,
        unique_buildings_mut: unique_buildings: BitMask128,
        unique_districts_mut: unique_districts: BitMask64,
        unique_units_mut: unique_units: BitMask192,
        village_history_mut: village_history: crate::entities::VillageHistory,
    }
}
// Absolute replacements clear the fractional part. Changes through
// gold_mut/faith_mut are in whole hundredths and keep the carry.
impl PlayerEdit<'_> {
    pub fn set_tech_progress_precise(&mut self, i: usize, n: i64) {
        self.player.tech_progress[i] = n.div_euclid(64) as i32;
        self.player.income_fractions.tech[i] = n.rem_euclid(64) as u8;
    }
    pub fn set_civic_progress_precise(&mut self, i: usize, n: i64) {
        self.player.civic_progress[i] = n.div_euclid(64) as i32;
        self.player.income_fractions.civic[i] = n.rem_euclid(64) as u8;
    }
    /// Add or spend hundredths without resetting the balance's fractional carry.
    pub fn change_gold(&mut self, cents: i64) {
        self.set_gold_precise(crate::income::balance_after(
            self.gold_precise(),
            cents.saturating_mul(crate::income::CENT),
        ));
    }
    pub fn change_faith(&mut self, cents: i64) {
        self.set_faith_precise(crate::income::balance_after(
            self.faith_precise(),
            cents.saturating_mul(crate::income::CENT),
        ));
    }
    pub fn set_gold(&mut self, n: i64) {
        self.player.gold = n;
        self.player.income_fractions.gold = 0;
    }
    pub fn set_treasury_income(&mut self, sample: crate::income::TreasuryIncome) {
        if self.player.treasury_income != sample {
            self.player.treasury_income = sample;
            self.log.push(Delta::TreasuryChanged {
                player: self.player.id,
            });
        }
    }

    pub fn set_gold_precise(&mut self, n: i64) {
        self.player.gold = n.div_euclid(64);
        self.player.income_fractions.gold = n.rem_euclid(64) as u8;
    }
    pub fn set_faith(&mut self, n: i64) {
        self.player.faith = n;
        self.player.income_fractions.faith = 0;
    }
    pub fn set_faith_precise(&mut self, n: i64) {
        self.player.faith = n.div_euclid(64);
        self.player.income_fractions.faith = n.rem_euclid(64) as u8;
    }
    pub fn set_lifetime_culture(&mut self, n: i64) {
        self.player.lifetime_culture = n;
        self.player.income_fractions.lifetime_culture = 0;
    }
    pub fn set_lifetime_culture_precise(&mut self, n: i64) {
        self.player.lifetime_culture = n.div_euclid(64);
        self.player.income_fractions.lifetime_culture = n.rem_euclid(64) as u8;
    }
    pub fn set_science_overflow(&mut self, n: i32) {
        self.player.science_overflow = n;
        self.player.income_fractions.science_overflow = 0;
    }
    pub fn set_science_overflow_precise(&mut self, n: i64) {
        self.player.science_overflow = n.div_euclid(64) as i32;
        self.player.income_fractions.science_overflow = n.rem_euclid(64) as u8;
    }
    pub fn set_culture_overflow(&mut self, n: i32) {
        self.player.culture_overflow = n;
        self.player.income_fractions.culture_overflow = 0;
    }
    pub fn set_culture_overflow_precise(&mut self, n: i64) {
        self.player.culture_overflow = n.div_euclid(64) as i32;
        self.player.income_fractions.culture_overflow = n.rem_euclid(64) as u8;
    }
}
