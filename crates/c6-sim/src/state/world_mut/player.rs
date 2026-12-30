//! Mutations that coordinate multiple player fields or affect other stores.
use super::{Player, PlayerId, WorldMut};
use crate::state::reports::ResearchCompletion;
use c6_core::Precise;
use c6_core::{BitMask128, CityId, CivicKind, GovernmentKind, PolicyKind, ResourceKind, TechKind};
mod moments;
mod promotion;
mod research;

impl WorldMut<'_> {
    pub fn set_research(&mut self, tree: crate::state::research::Research) {
        self.state.research = Some(tree);
    }

    pub fn retire_person(
        &mut self,
        owner: PlayerId,
        bonus: c6_rules::great_people::actions::Legacy,
    ) {
        self.operation(|this| {
            this.edit_player_facts(owner, |facts| facts.gp_bonuses.insert(bonus as usize));
            if bonus.changes_building_yield() {
                // Apply to every existing city, including those with no host building yet.
                for city in this.state.players.get(owner).unwrap().cities.clone() {
                    this.edit_city(city, |c| {
                        c.building_legacies.insert(bonus as usize);
                    });
                }
            }
            if bonus == c6_rules::great_people::actions::Legacy::OceanNavigation {
                this.refresh_sight(owner);
            }
        })
    }

    pub fn great_people_mut(&mut self) -> &mut crate::state::great_people::GreatPeople {
        &mut self.state.great_people
    }

    pub fn change_person_points(
        &mut self,
        player: PlayerId,
        class: c6_rules::GreatPersonClass,
        delta: i32,
    ) -> bool {
        self.change_person_points_precise(player, class, Precise::from_hundredths(delta).0)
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
        let old = Precise::from_parts(*balance, *fraction).0;
        let next = old.saturating_add(delta).clamp(0, i64::from(i32::MAX) * 64);
        if old == next {
            return false;
        }
        let change = Precise(next - old).trunc_whole() as i32;
        (*balance, *fraction) = Precise(next).parts_i32();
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

        true
    }

    pub fn edit_player_facts<R>(
        &mut self,
        id: PlayerId,
        edit: impl FnOnce(&mut crate::state::entities::PlayerFacts) -> R,
    ) -> R {
        self.edit_player(id, |p| edit(&mut p.facts))
    }

    pub fn edit_player<R>(&mut self, id: PlayerId, edit: impl FnOnce(&mut Player) -> R) -> R {
        self.try_edit_player(id, edit).expect("live player")
    }

    pub fn try_edit_player<R>(
        &mut self,
        id: PlayerId,
        edit: impl FnOnce(&mut Player) -> R,
    ) -> Option<R> {
        self.operation(|this| {
            let p = this.state.players.get_mut(id)?;
            let inputs = |p: &Player| {
                (
                    p.facts.clone(),
                    p.kind,
                    p.alive,
                    p.team,
                    p.city_state,
                    p.government_legacies,
                    p.policy_adjacencies.clone(),
                    p.transferred_bonuses.clone(),
                    p.free_luxuries.clone(),
                    p.cities.clone(),
                )
            };
            let before = inputs(p);
            let result = edit(p);
            let change = if inputs(p) == before {
                super::Change::Account(id)
            } else {
                super::Change::Player(id)
            };
            this.state.changed(change);
            Some(result)
        })
    }
    /// Losing or restoring a major can change imports and resource visibility for every minor.
    pub fn set_alive(&mut self, id: PlayerId, alive: bool) {
        self.operation(|this| {
            let player = this.state.players.get_mut(id).unwrap();
            if player.alive != alive {
                player.alive = alive;
                if !alive {
                    player.research_reports.clear();
                }
                this.state.changed(super::Change::Relations(id, id));
                this.runtime.changes.roster_changed = true;
            }
        })
    }
    pub fn retain_district_bonus(
        &mut self,
        id: PlayerId,
        city: CityId,
        minor: c6_rules::CityState,
    ) {
        self.operation(|this| {
            let bonuses = &mut this.state.players.get_mut(id).unwrap().transferred_bonuses;
            if !bonuses.contains(&(city, minor)) {
                bonuses.push((city, minor));
                this.state.changed(super::Change::Player(id));
                this.runtime.changes.supply_changed = true;
            }
        })
    }
    pub fn detach_district_bonus(&mut self, id: PlayerId, minor: c6_rules::CityState) {
        self.operation(|this| {
            let bonuses = &mut this.state.players.get_mut(id).unwrap().transferred_bonuses;
            let before = bonuses.len();
            bonuses.retain(|&(_, kind)| kind != minor);
            if before != bonuses.len() {
                this.state.changed(super::Change::Player(id));
                this.runtime.changes.supply_changed = true;
            }
        })
    }
}

impl Player {
    pub fn random_agendas(&self) -> [Option<c6_rules::RandomAgenda>; 2] {
        [self.opening_agenda, self.civic_agenda]
    }

    /// Standalone players have no handicap until configured.
    pub fn difficulty(&self) -> Option<c6_rules::Difficulty> {
        self.human_difficulty.or(self.computer_difficulty)
    }
    pub fn computer_difficulty(&self) -> Option<c6_rules::Difficulty> {
        if self.human_difficulty.is_some() {
            None
        } else {
            self.computer_difficulty
        }
    }

    /// Lifetime advances by this player. Transferring the host city has
    /// no effect on the count or on eligibility for successor projects.
    pub fn project_completions(&self, kind: c6_core::ProjectKind) -> u32 {
        self.project_counts.get(kind.index()).copied().unwrap_or(0)
    }

    pub fn record_building_construction(&mut self) {
        self.buildings_constructed = self.buildings_constructed.wrapping_add(1);
    }

    /// GameSummary counts an original wonder in both construction series.
    pub fn record_wonder_construction(&mut self) {
        self.record_building_construction();
        self.wonders_constructed = self.wonders_constructed.wrapping_add(1);
    }

    pub fn record_specialty_district(&mut self) {
        let count = &mut self.specialty_districts_constructed;
        *count = count.wrapping_add(1);
    }

    pub fn record_project(&mut self, kind: c6_core::ProjectKind) {
        let i = kind.index();
        let counts = &mut self.project_counts;
        if i >= counts.len() {
            counts.resize(i + 1, 0);
        }
        counts[i] = counts[i].wrapping_add(1);
    }
}

impl WorldMut<'_> {
    /// Host cities can belong to distinct players. Publish both relationships
    /// on a move, just one for new envoy or import effects, and none for ordinary progress.
    fn change_posting(&mut self, player: PlayerId, change: impl FnOnce(&mut Player)) -> bool {
        self.operation(|this| {
            this.state.changed(super::Change::Player(player));
            let Some(p) = this.state.players.get_mut(player) else {
                return false;
            };
            let posting = |p: &Player| {
                p.ambassador().map(|(city, multiplier)| {
                    use c6_rules::GovernorPromotion::{Affluence, ForeignInvestor};
                    let imports = p.facts.governors.earned[c6_rules::GovernorKind::Amani as usize]
                        & (Affluence.bit() | ForeignInvestor.bit());
                    (city, multiplier, imports)
                })
            };
            let citadel = |p: &Player| {
                let city = p.facts.governor_assignments[c6_rules::GovernorKind::Moksha as usize];
                p.has_established_promotion(city, c6_rules::GovernorPromotion::CitadelOfGod)
                    .then_some(city)
            };
            let logistics = |p: &Player| {
                let city = p.facts.governor_assignments[c6_rules::GovernorKind::Magnus as usize];
                p.has_established_promotion(city, c6_rules::GovernorPromotion::SurplusLogistics)
                    .then_some(city)
            };
            let merchant = c6_rules::GovernorPromotion::RenewableEnergy.governor() as usize;
            let old_post = p.facts.governor_assignments[merchant];
            let growth = logistics(p);
            let protected = citadel(p);
            let before = posting(p);
            change(p);
            let after = posting(p);
            let lost_growth = growth.filter(|_| growth != logistics(p));
            let lost_protection = protected.filter(|_| protected != citadel(p));
            if old_post != p.facts.governor_assignments[merchant]
                && this
                    .state
                    .cities
                    .get(old_post)
                    .is_some_and(|c| !c.pending_renewables.is_empty())
            {
                this.edit_city(old_post, |c| c.pending_renewables.clear());
            }
            // Detaching Citadel explicitly sets both ignore flags to false,
            // including any value copied by an earlier conquest.
            if let Some(city) = lost_protection
                && this
                    .state
                    .cities
                    .get(city)
                    .is_some_and(|c| c.inherited_religion.protected)
            {
                this.edit_city(city, |c| c.inherited_religion.protected = false);
            }
            // AdjustCityGrowth adds +51 ticks on establishment and -52 on
            // removal. Only the uncancelled tick survives the live promotion.
            if let Some(city) = lost_growth {
                this.edit_city(city, |c| c.growth_rounding_q8 -= 1);
            }
            if before == after {
                return false;
            }
            let mut previous = None;
            for (city, ..) in [before, after].into_iter().flatten() {
                if let Some(c) = this.state.cities.get(city)
                    && c.owner != player
                    && previous != Some(c.owner)
                {
                    this.state.waypoints.clear();
                    this.runtime.changes.diplomacy_changed(
                        &mut this.state.derived,
                        player,
                        c.owner,
                    );
                    previous = Some(c.owner);
                }
            }
            true
        })
    }

    pub fn appoint_governor(&mut self, player: PlayerId, governor: c6_rules::GovernorKind) {
        self.change_posting(player, |p| p.appoint_governor(governor));
    }

    pub fn assign_governor(
        &mut self,
        player: PlayerId,
        governor: c6_rules::GovernorKind,
        city: CityId,
    ) {
        self.change_posting(player, |p| {
            p.appoint_governor(governor);
            p.unassign_governor(city);
            let previous = p.facts.governor_assignments[governor as usize];
            if previous.is_some() {
                p.unassign_governor(previous);
            }
            p.facts.governor_assignments[governor as usize] = city;
        });
    }

    pub fn edit_governors(
        &mut self,
        player: PlayerId,
        update: impl FnOnce(
            &mut crate::state::governors::Governors,
            &mut [CityId; c6_rules::GovernorKind::COUNT],
        ),
    ) {
        self.change_posting(player, |p| {
            update(&mut p.facts.governors, &mut p.facts.governor_assignments)
        });
    }
    pub fn unassign_governor(&mut self, player: PlayerId, city: CityId) {
        self.change_posting(player, |p| p.unassign_governor(city));
    }
    pub fn neutralize_governor(&mut self, player: PlayerId, city: CityId, turns: u8) {
        self.change_posting(player, |p| {
            if let Some(g) = p.governor_at(city) {
                p.unassign_governor(city);
                p.facts.governors.neutralized[g as usize] = turns;
            }
        });
    }
    pub fn advance_governors(&mut self, player: PlayerId) -> bool {
        self.change_posting(player, Player::advance_governors)
    }
}

impl Player {
    pub fn set_envoys_available(&mut self, count: u16) {
        if count > self.envoys_available {
            self.envoys_considered = false;
        }
        self.envoys_available = count;
    }

    pub fn set_governor_titles(&mut self, count: u8) {
        if self.kind != crate::state::PlayerKind::Major {
            return;
        }
        let count = if count > self.governor_titles {
            let spent: u8 = c6_rules::GovernorKind::ALL
                .into_iter()
                .map(|g| self.governor_title_count(g))
                .sum();
            // Reopen review even when the lifetime limit absorbs the award.
            self.facts.governors.considered = false;
            count.min(c6_rules::GovernorKind::TITLE_LIMIT.saturating_sub(spent))
        } else {
            count
        };
        self.governor_titles = count;
    }

    pub fn consider_governors(&mut self) {
        self.facts.governors.considered = true;
    }

    /// Switching controller always removes the previous controller's handicap.
    pub fn set_human_difficulty(&mut self, difficulty: Option<c6_rules::Difficulty>) {
        self.computer_difficulty = None;
        self.human_difficulty = difficulty;
    }
    pub fn set_computer_difficulty(&mut self, difficulty: Option<c6_rules::Difficulty>) {
        self.human_difficulty = None;
        self.computer_difficulty = difficulty;
    }
    pub fn set_current_tech(&mut self, value: Option<TechKind>) {
        self.current_tech = value;
        self.queued_techs.clear();
    }

    pub fn set_tech_queue(&mut self, items: &[TechKind]) {
        let mut iter = items.iter().copied();
        self.set_current_tech(iter.next());
        self.queued_techs.extend(iter);
    }

    pub fn set_techs(&mut self, known: BitMask128) {
        if self.facts.techs != known {
            self.facts.techs = known;
        }
    }
    pub fn set_current_civic(&mut self, value: Option<CivicKind>) {
        self.current_civic = value;
        self.queued_civics.clear();
    }

    pub fn set_civic_queue(&mut self, items: &[CivicKind]) {
        let mut iter = items.iter().copied();
        self.set_current_civic(iter.next());
        self.queued_civics.extend(iter);
    }

    pub fn set_civics(&mut self, known: BitMask128) {
        if self.facts.civics != known {
            self.facts.civics = known;
        }
    }
    /// Resources::ChangeReservedResourceAmount operates on the seat's
    /// aggregate and clamps releases at zero, even across different cities.
    pub fn change_reserved_resource(&mut self, kind: ResourceKind, delta: i32) {
        let holds = &mut self.strategic_reservations;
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

    /// The permanent player requirements grant one title for the district
    /// and one per distinct Government Plaza building.
    pub fn grant_plaza_title(&mut self, building: Option<c6_core::BuildingKind>) {
        let grants = &mut self.facts.governors;
        let first = match building {
            None => !std::mem::replace(&mut grants.plaza_title, true),
            Some(kind) => grants.building_titles.insert(kind.index()),
        };
        if first {
            self.set_governor_titles(self.governor_titles.saturating_add(1));
        }
    }
    pub fn attach_nalanda_reward(&mut self) {
        if self.nalanda_reward == crate::state::NalandaReward::Unavailable {
            self.nalanda_reward = crate::state::NalandaReward::Attached;
        }
    }
    pub fn claim_nalanda_technology(&mut self) -> bool {
        if self.nalanda_reward != crate::state::NalandaReward::Attached {
            return false;
        }
        self.nalanda_reward = crate::state::NalandaReward::Granted;
        true
    }
    pub fn retain_specialty_requirement(
        &mut self,
        city: CityId,
        source: c6_rules::ModifierSource,
        threshold: u8,
    ) {
        if !self.retained_specialty_requirement(city, source, threshold) {
            self.transferred_specialties.push((city, source, threshold));
        }
    }

    pub fn set_policy_adjacency(&mut self, city: CityId, card: PolicyKind, value: Option<i32>) {
        if self.policy_adjacency(city, card) == value {
            return;
        }
        let entries = &mut self.policy_adjacencies;
        entries.retain(|&(c, k, _)| c != city || k != card);
        if let Some(n) = value {
            entries.push((city, card, n));
        }
    }

    fn detach_specialty_policies(&mut self, keep: impl Fn(PolicyKind) -> bool) {
        self.policy_adjacencies.retain(|&(_, card, _)| keep(card));
        self.transferred_specialties.retain(|&(_, source, _)| {
            !matches!(source, c6_rules::ModifierSource::Policy(card) if !keep(card))
        });
    }

    pub fn set_government(&mut self, gov: GovernmentKind) {
        if self.facts.government != gov {
            self.transferred_specialties.retain(|&(_, source, _)| {
                !matches!(source, c6_rules::ModifierSource::Government(_))
            });
            self.facts.government = gov;
            if gov.is_some() {
                self.governments_used.insert(gov.index());
            }
        }
    }
    pub fn change_government(
        &mut self,
        gov: GovernmentKind,
        turn: u32,
        pending: Option<crate::state::Anarchy>,
    ) {
        self.set_government(gov);
        self.detach_specialty_policies(|_| false);
        self.government_changed_on = Some(turn);
        self.anarchy = pending;
        self.facts.active_policies.clear();
        self.facts.restored_policies.clear();
        self.policy_positions.clear();
        self.government_review = crate::state::GovernmentReview::Considered;
        self.last_policy_change = None;
        self.policy_unlocked_this_turn = gov.is_some();
    }

    pub fn remember_government(&mut self, tier: u8, gov: GovernmentKind) {
        if let Some(i) = tier.checked_sub(1)
            && let Some(last) = self.last_governments.get_mut(usize::from(i))
        {
            *last = gov;
        }
    }
    pub fn remove_policy(&mut self, i: usize) {
        let removed = self.facts.active_policies.remove(i);
        self.facts.restored_policies.retain(|&k| k != removed);
        self.detach_specialty_policies(|k| k != removed);
        if !self.policy_positions.is_empty() {
            self.policy_positions.remove(i);
        }
    }
    /// SlotPolicy records a first enactment. Rebuilding slots after a
    /// government or wonder change only restores previous placements.
    pub fn enact_policy(&mut self, policy: PolicyKind) {
        self.enacted_policies.insert(policy.index());
    }
    pub fn set_additional_policy_slots(&mut self, slots: Vec<c6_rules::PolicySlotKind>) {
        if self.additional_policy_slots != slots {
            self.additional_policy_slots = slots;
        }
    }

    /// BuildSlots follows a full retraction and does not enact any card.
    pub fn restore_policy_slots(&mut self, assignments: &[crate::state::PolicyPlacement]) {
        self.set_policy_slots(&[]);
        self.set_policy_slots(assignments);
        self.facts
            .restored_policies
            .clone_from(&self.facts.active_policies);
    }

    pub fn set_policy_slots(&mut self, assignments: &[crate::state::PolicyPlacement]) {
        // Clearing a slot retracts its card, even when it moves to another slot.
        let cards = &self.facts.active_policies;
        let positions = &self.policy_positions;
        let unchanged = |card| {
            let old = cards
                .iter()
                .position(|&k| k == card)
                .and_then(|i| positions.get(i));
            assignments
                .iter()
                .any(|a| a.policy == card && old.is_none_or(|&pos| pos == a.position))
        };
        self.facts.restored_policies.retain(|&card| unchanged(card));
        self.policy_adjacencies
            .retain(|&(_, card, _)| unchanged(card));
        self.transferred_specialties.retain(|&(_, source, _)| {
            !matches!(source, c6_rules::ModifierSource::Policy(card) if !unchanged(card))
        });

        self.facts.active_policies.clear();
        self.policy_positions.clear();
        for a in assignments {
            self.facts.active_policies.push(a.policy);
            self.policy_positions.push(a.position);
        }
    }
    /// Unpositioned scenario grants use automatic placement on the next rebuild.
    pub fn active_policies_mut(&mut self) -> &mut Vec<PolicyKind> {
        self.detach_specialty_policies(|_| false);
        self.policy_positions.clear();
        self.facts.restored_policies.clear();

        &mut self.facts.active_policies
    }
    pub fn record_unit_production_rounding(&mut self, kind: c6_core::UnitKind, delta: i32) {
        let rows = &mut self.unit_production_rounding;
        match rows.binary_search_by_key(&kind, |row| row.0) {
            Ok(i) => rows[i].1 += delta,
            Err(i) => rows.insert(i, (kind, delta)),
        }
    }

    pub fn record_training(&mut self, kind: c6_core::UnitKind) {
        if let Some(count) = self.unit_counts.get_mut(kind.index()) {
            *count = count.saturating_add(1);
        }
    }
}

impl Player {
    /// XP2 applies each whole-point award or penalty to the same tracked
    /// value. Only team progress reporting uses a minimum of zero.
    pub fn change_diplomatic_victory_points(&mut self, amount: i32) {
        self.diplomatic_victory_points += amount;
    }

    /// Apply one Congress transaction. Even when spending exceeds the
    /// balance the next credit counts in full toward gross receipts.
    pub fn change_diplomatic_favor(&mut self, amount: i32) {
        let p = self;
        p.diplomatic_favor = p.diplomatic_favor.wrapping_add(amount).max(0);
        p.lifetime_favor_received = p.lifetime_favor_received.wrapping_add(amount.max(0));
    }

    /// Stats samples the balance once per activation. Nobel Peace uses
    /// the signed interval change, while lifetime gains exclude losses.
    pub fn record_favor_at_activation(&mut self) {
        let p = self;
        p.new_favor = p.diplomatic_favor - p.favor_at_activation;
        p.favor_at_activation = p.diplomatic_favor;
        p.lifetime_favor_gained = p.lifetime_favor_gained.wrapping_add(p.new_favor.max(0));
    }

    pub fn save_score(&mut self, turn: u32, score: i32) {
        self.score_turn = Some(turn);
        self.score = score;
    }
}

// Absolute replacements clear the fractional part. Changes through
// gold and faith are in whole hundredths and keep the carry.
impl Player {
    pub fn set_tech_progress_precise(&mut self, i: usize, n: i64) {
        (self.tech_progress[i], self.income_fractions.tech[i]) = Precise(n).parts_i32();
    }
    pub fn set_civic_progress_precise(&mut self, i: usize, n: i64) {
        (self.civic_progress[i], self.income_fractions.civic[i]) = Precise(n).parts_i32();
    }
    /// Add or spend hundredths without resetting the balance's fractional carry.
    pub fn change_gold(&mut self, cents: i64) {
        self.set_gold_precise(crate::state::income::balance_after(
            self.gold_precise(),
            cents.saturating_mul(crate::state::income::CENT),
        ));
    }
    pub fn change_faith(&mut self, cents: i64) {
        self.set_faith_precise(crate::state::income::balance_after(
            self.faith_precise(),
            cents.saturating_mul(crate::state::income::CENT),
        ));
    }
    pub fn set_gold(&mut self, n: i64) {
        self.gold = n;
        self.income_fractions.gold = 0;
    }
    pub fn set_treasury_income(&mut self, sample: crate::state::income::TreasuryIncome) {
        if self.treasury_income != sample {
            self.treasury_income = sample;
        }
    }

    pub fn set_gold_precise(&mut self, n: i64) {
        (self.gold, self.income_fractions.gold) = Precise(n).parts();
    }
    pub fn set_faith(&mut self, n: i64) {
        self.faith = n;
        self.income_fractions.faith = 0;
    }
    pub fn set_faith_precise(&mut self, n: i64) {
        (self.faith, self.income_fractions.faith) = Precise(n).parts();
    }
    pub fn set_lifetime_culture(&mut self, n: i64) {
        self.lifetime_culture = n;
        self.income_fractions.lifetime_culture = 0;
    }
    pub fn set_lifetime_culture_precise(&mut self, n: i64) {
        (
            self.lifetime_culture,
            self.income_fractions.lifetime_culture,
        ) = Precise(n).parts();
    }
    pub fn set_science_overflow(&mut self, n: i32) {
        self.science_overflow = n;
        self.income_fractions.science_overflow = 0;
    }
    pub fn set_science_overflow_precise(&mut self, n: i64) {
        (
            self.science_overflow,
            self.income_fractions.science_overflow,
        ) = Precise(n).parts_i32();
    }
    pub fn set_culture_overflow(&mut self, n: i32) {
        self.culture_overflow = n;
        self.income_fractions.culture_overflow = 0;
    }
    pub fn set_culture_overflow_precise(&mut self, n: i64) {
        (
            self.culture_overflow,
            self.income_fractions.culture_overflow,
        ) = Precise(n).parts_i32();
    }
}
