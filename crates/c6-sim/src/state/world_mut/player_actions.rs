use super::WorldMut;

use c6_core::{CityId, CivicKind, GovernmentKind, PlayerId, PolicyKind, ResourceKind, TechKind};
use c6_core::{EntityId, UnitId};
use c6_rules::{Difficulty, PolicySlotKind};

use c6_rules::CityState;
impl WorldMut<'_> {
    pub fn retain_city_specialty_requirements(
        &mut self,
        id: PlayerId,
        city: CityId,
        threshold: u8,
    ) {
        let Some(p) = self.state.players.get(id) else {
            return;
        };
        let government = p.government;
        let active = p.active_policies.clone();
        let effective: Vec<_> = active
            .into_iter()
            .filter(|&card| p.has_policy_effects(card))
            .collect();
        let requires = |m: &c6_rules::ModifierDef| matches!(m.predicate, c6_rules::Predicate::SpecialtyDistricts(n) if n == threshold);
        let mut sources = Vec::new();
        if government.is_some()
            && self
                .state
                .rules()
                .government(government)
                .modifiers
                .iter()
                .any(requires)
        {
            sources.push(c6_rules::ModifierSource::Government(government));
        }
        for card in effective {
            if self
                .state
                .rules()
                .policy(card)
                .modifiers
                .iter()
                .any(requires)
            {
                sources.push(c6_rules::ModifierSource::Policy(card));
            }
        }
        if let Some(p) = self.state.players.get_mut(id) {
            for source in sources {
                p.retain_specialty_requirement(city, source, threshold);
            }
            self.state.local_income(city);
        }
    }

    pub fn restore_policy_loadout(
        &mut self,
        id: PlayerId,
        grants: Vec<PolicySlotKind>,
        cards: &[crate::state::PolicyPlacement],
        lost_slot: bool,
        rejected: c6_core::BitMask192,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            let previous = p.active_policies.clone();
            p.set_additional_policy_slots(grants);
            p.facts.rejected_policies = rejected;
            p.restore_policy_slots(cards);
            p.last_policy_change = None;
            if !lost_slot {
                p.policy_unlocked_this_turn = true;
            }
            self.loadout_changed(id, previous, None);
        }
    }

    fn policy_changed(&mut self, id: PlayerId, card: PolicyKind) {
        self.governance_modifiers(id, self.state.rules().policy(card).modifiers.iter());
    }

    // Moving a card between slots also clears its retained district counts.
    fn loadout_changed(
        &mut self,
        id: PlayerId,
        previous: Vec<PolicyKind>,
        government: Option<GovernmentKind>,
    ) {
        let p = self.state.players.get(id).unwrap();
        let mut cards = previous;
        for &k in &p.active_policies {
            if !cards.contains(&k) {
                cards.push(k);
            }
        }
        let rules = self.state.rules();
        let governments = [government, government.map(|_| p.government)];
        self.governance_modifiers(
            id,
            cards
                .into_iter()
                .flat_map(|k| &rules.policy(k).modifiers)
                .chain(
                    governments
                        .into_iter()
                        .flatten()
                        .filter(|k| k.is_some())
                        .flat_map(|k| &rules.government(k).modifiers),
                ),
        );
    }

    fn governance_modifiers<'m>(
        &mut self,
        id: PlayerId,
        effects: impl Iterator<Item = &'m c6_rules::ModifierDef>,
    ) {
        use c6_rules::{Channel::*, ModifierOp, TargetKind::*};
        let (mut player, mut cities, mut plots, mut units, mut trade) =
            (false, false, false, false, false);
        for m in effects {
            match m.target {
                Player => player = true,
                City => cities = true,
                Plot => plots = true,
                Unit | Combat => units = true,
            }
            if matches!(m.op, ModifierOp::SetFlag(_)) {
                player = true;
                cities = true;
                units = true;
            }
            plots |= matches!(m.channel, Appeal | FeatureAppeal);
            trade |= matches!(
                m.channel,
                TradeSent
                    | TradeReceived
                    | TradePost
                    | TradeToDestination
                    | TradeToOrigin
                    | TradeYieldPercent
                    | TradeRouteBonus
                    | InternationalTradeYieldPercent
            );
        }
        if player || plots {
            self.state.player_tables(id);
        } else {
            self.state.touch_player(id);
        }
        if units {
            self.refresh_unit_effects(id);
        }
        if cities || plots {
            let ids = self.state.players.get(id).unwrap().cities.clone();
            for &city in &ids {
                self.state.city_tables(city);
            }
            if plots {
                self.state.owned_yields(&ids);
            } else {
                for city in ids {
                    self.state.local_income(city);
                }
            }
        }
        if trade {
            self.state.player_trade(id);
        }
    }

    pub fn remove_active_policy(&mut self, id: PlayerId, card: PolicyKind) {
        if let Some(p) = self.state.players.get_mut(id)
            && let Some(i) = p.active_policies.iter().position(|&kind| kind == card)
        {
            p.remove_policy(i);
            self.policy_changed(id, card);
        }
    }

    pub fn lose_government_legacy(&mut self, id: PlayerId, tier: u8) -> bool {
        let rules = self.state.rules();
        let Some(p) = self.state.players.get_mut(id) else {
            return false;
        };
        let previous = p.active_policies.clone();
        let mut changed = false;
        for gov in rules.governments.iter().filter(|g| g.tier == tier) {
            if !p.government_legacies.remove(gov.kind.index()) {
                continue;
            }
            if let Some(i) = p.active_policies.iter().position(|&k| {
                rules.policy(k).restriction == c6_rules::PolicyRestriction::Legacy(gov.kind)
            }) {
                p.remove_policy(i);
                p.last_policy_change = None;
                changed = true;
            }
        }
        if changed {
            self.loadout_changed(id, previous, None);
        }
        changed
    }

    pub fn apply_policy_change(
        &mut self,
        id: PlayerId,
        price: i64,
        turn: u32,
        slots: &[crate::state::PolicyPlacement],
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            if price > 0 {
                p.gold -= price;
                p.policy_unlocked_this_turn = true;
            }
            p.last_policy_change = Some(turn);
            p.set_policy_slots(slots);
            self.state.touch_player(id);
        }
    }

    pub fn set_great_person_earnings(
        &mut self,
        id: PlayerId,
        earned: [i32; c6_rules::GreatPersonClass::COUNT],
        fractions: crate::state::great_people::Fractions,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.gp_earned = earned;
            p.gp_fractions = fractions;
            self.state.touch_player(id);
        }
    }

    pub fn add_great_person_earned(
        &mut self,
        id: PlayerId,
        class: c6_rules::GreatPersonClass,
        points: i32,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            let amount = &mut p.gp_earned[class as usize];
            *amount = amount.saturating_add(points);
            self.state.touch_player(id);
        }
    }

    pub fn attach_nalanda_reward(&mut self, id: PlayerId, attach: bool, grant: bool) -> bool {
        let Some(p) = self.state.players.get_mut(id) else {
            return false;
        };
        if attach {
            p.attach_nalanda_reward();
        }
        let awarded = grant && p.claim_nalanda_technology();
        self.state.touch_player(id);
        awarded
    }

    pub fn complete_lagrange_laser(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.space.lagrange_lasers = p.space.lagrange_lasers.saturating_add(1);
            self.state.touch_player(id);
        }
    }
    pub fn set_space_stage(&mut self, id: PlayerId, stage: u8) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.space.space_stage = stage;
            self.state.touch_player(id);
        }
    }
    pub fn advance_expedition(&mut self, id: PlayerId, speed: u16) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.space.expedition_distance = p.space.expedition_distance.saturating_add(speed);
            self.state.touch_player(id);
        }
    }
    pub fn record_promotion_choice(&mut self, id: PlayerId, promotion: c6_core::PromotionKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            if let Some((_, n)) = p
                .promotion_history
                .iter_mut()
                .find(|(k, _)| *k == promotion)
            {
                *n += 1;
            } else {
                p.promotion_history.push((promotion, 1));
            }
            self.state.touch_player(id);
        }
    }
    pub fn consume_influence_for_envoys(&mut self, id: PlayerId, threshold: i32, envoys: u16) {
        if let Some(p) = self.state.players.get_mut(id) {
            while threshold > 0 && p.influence_points >= threshold {
                p.influence_points -= threshold;
                p.set_envoys_available(p.envoys_available.saturating_add(envoys));
            }
            self.state.touch_player(id);
        }
    }
    pub fn grant_building_government_legacy(
        &mut self,
        id: PlayerId,
        building: c6_core::BuildingKind,
        tier: u8,
    ) {
        let rules = self.state.rules();
        if let Some(p) = self.state.players.get_mut(id) {
            p.grant_plaza_title(Some(building));
            crate::progression::government::unlock_legacy(rules, p, tier);
            self.state.touch_player(id);
        }
    }
    pub fn trigger_player_boost(&mut self, id: PlayerId, reward: c6_rules::boosts::Reward) -> bool {
        use c6_rules::boosts::Reward::*;
        let Some(p) = self.state.players.get_mut(id) else {
            return false;
        };
        let added = match reward {
            Eureka(t) => p.tech_boosts.insert(t.index()),
            Inspiration(c) => p.civic_boosts.insert(c.index()),
        };
        if added {
            self.state.touch_player(id);
        }
        added
    }
    pub fn record_silent_tech_boost(&mut self, id: PlayerId, tech: TechKind) {
        if let Some(p) = self.state.players.get_mut(id)
            && !p.has_tech(tech)
        {
            p.tech_boosts.insert(tech.index());
            self.state.touch_player(id);
        }
    }

    pub fn spend_stockpile_cost(
        &mut self,
        id: PlayerId,
        resource: ResourceKind,
        amount: i32,
        reserve: bool,
        is_unit: bool,
    ) -> bool {
        let Some(p) = self.state.players.get_mut(id) else {
            return false;
        };
        if p.kind != crate::state::PlayerKind::Major && is_unit {
            return false;
        }
        if reserve {
            p.change_reserved_resource(resource, -amount);
        }
        let stock = &mut p.strategic_stock[resource.index()];
        *stock = (*stock - amount).max(0);
        self.state.touch_player(id);
        true
    }
    pub fn cap_stockpile(&mut self, id: PlayerId, cap: i32, held: [i32; 64]) {
        if let Some(p) = self.state.players.get_mut(id) {
            for (amount, reserved) in p.strategic_stock.iter_mut().zip(held) {
                *amount = (*amount).min(cap + reserved);
            }
            self.state.touch_player(id);
        }
    }
    pub fn record_resource_rates(&mut self, id: PlayerId, extracted: bool, rates: [i32; 64]) {
        if let Some(p) = self.state.players.get_mut(id) {
            let rows = if extracted {
                &mut p.extracted_resources
            } else {
                &mut p.unit_demand
            };
            rows.clear();
            for (i, amount) in rates.into_iter().enumerate() {
                if amount != 0 {
                    rows.push((ResourceKind::new(i as u16), amount));
                }
            }
            self.state.touch_player(id);
        }
    }
    pub fn credit_stockpile(&mut self, id: PlayerId, resource: ResourceKind, amount: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.strategic_stock[resource.index()] += amount;
            self.state.touch_player(id);
        }
    }
    pub fn settle_unit_upkeep(
        &mut self,
        id: PlayerId,
        requested: [i32; 64],
        held: [i32; 64],
        demand: &mut [i32; 64],
        pay: bool,
    ) -> Option<([i32; 64], bool)> {
        let p = self.state.players.get_mut(id)?;
        let mut rates = Vec::new();
        for (i, amount) in requested.into_iter().enumerate() {
            if amount != 0 {
                rates.push((ResourceKind::new(i as u16), amount));
            }
        }
        p.unit_demand = rates;
        let mut penalties = [0; 64];
        if pay {
            let mut shortages = c6_core::BitMask64::EMPTY;
            for (i, (stock, needed)) in p.strategic_stock.iter_mut().zip(*demand).enumerate() {
                if needed == 0 {
                    continue;
                }
                let paid = needed.min(*stock - held[i]);
                *stock -= paid;
                demand[i] = paid;
                if paid < needed {
                    shortages.insert(i);
                    let percent = i64::from(needed - paid) * 100 / i64::from(needed);
                    penalties[i] = ((percent * 256 / 100) * 20 / 256) as i32;
                }
            }
            let any_shortage = !shortages.is_empty();
            p.shortages = shortages;
            self.state.touch_player(id);
            return Some((penalties, any_shortage));
        }
        self.state.touch_player(id);
        Some((penalties, false))
    }
    pub fn clear_power_fuel(&mut self, id: PlayerId) {
        self.state.players.get_mut(id).unwrap().power_fuel.clear();
        self.state.touch_player(id);
    }
    pub fn spend_power_fuel(&mut self, id: PlayerId, fuel: ResourceKind, units: i32) {
        let p = self.state.players.get_mut(id).unwrap();
        p.strategic_stock[fuel.index()] -= units;
        if let Some((_, n)) = p.power_fuel.last_mut().filter(|(r, _)| *r == fuel) {
            *n += units;
        } else {
            p.power_fuel.push((fuel, units));
        }
        self.state.touch_player(id);
    }
    pub fn award_competition(
        &mut self,
        id: PlayerId,
        kind: c6_rules::CompetitionKind,
        first: bool,
        top: bool,
        bottom: bool,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            let b = &mut p.competition_rewards;
            use c6_rules::CompetitionKind::*;
            match kind {
                SpaceStation => {
                    b.expedition_speed += 3 * u16::from(first);
                    b.space_production += 40 * u16::from(top) + 20 * u16::from(bottom);
                }
                WorldGames => {
                    b.campus_tourism += 2 * u16::from(first);
                    b.stadium_tourism += 2 * u16::from(top) + u16::from(bottom);
                }
                NobelPhysics => {
                    b.university_accumulation += u16::from(first);
                    b.lab_accumulation += u16::from(top);
                }
                NobelLiterature => {
                    b.band_discount += 20 * u16::from(first);
                    b.band_sales +=
                        50 * u16::from(first) + 75 * u16::from(top) + 25 * u16::from(bottom);
                }
                WorldsFair if first => {
                    b.free_points += 100;
                }
                _ => {}
            }
            self.state.touch_player(id);
        }
    }
    pub fn spend_currency(
        &mut self,
        id: PlayerId,
        currency: crate::economy::Currency,
        amount: i64,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            match currency {
                crate::economy::Currency::Gold => p.change_gold(-amount),
                crate::economy::Currency::Faith => p.change_faith(-amount),
            };
            self.state.touch_player(id);
        }
    }
    pub fn record_completed_tech(&mut self, id: PlayerId, def: &c6_rules::TechDef) {
        if let Some(p) = self.state.players.get_mut(id) {
            crate::progression::record_tech(p, def);
            p.district_discounts = None;
            self.vote_tech(id, def.kind);
            self.apply_unlocks(id, self.state.rules().unlocks.tech(def.kind));
        }
    }
    pub fn record_completed_civic(&mut self, id: PlayerId, def: &c6_rules::CivicDef) {
        if let Some(p) = self.state.players.get_mut(id) {
            crate::progression::record_civic(p, def);
            p.district_discounts = None;
            self.vote_civic(id, def.kind);
            self.civic_effects(id, def.kind);
        }
    }
    pub fn finish_civic(&mut self, id: PlayerId, civic: CivicKind, opens: bool) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.finish_civic(civic);
            if p.government_review != crate::state::GovernmentReview::Considered {
                p.government_review = if opens {
                    crate::state::GovernmentReview::CivicUnlock
                } else {
                    crate::state::GovernmentReview::None
                };
            }
            p.policy_unlocked_this_turn = true;
            self.state.touch_player(id);
        }
    }
    pub fn record_concert(
        &mut self,
        id: PlayerId,
        unit: c6_core::UnitId,
        plot: c6_core::PlotId,
        album_sales: i32,
        advances: bool,
        capped: bool,
    ) {
        if let Some(p) = self.state.players.get_mut(id)
            && let Some(b) = p.tourism.bands.iter_mut().find(|b| b.unit == unit)
        {
            b.sales += album_sales;
            b.played.push(plot);
            if advances {
                b.max_promotions |= capped;
                if b.level < c6_rules::ConcertResult::MAX_LEVEL {
                    b.level += 1;
                } else {
                    b.max_level = true;
                }
            }
            self.state.touch_player(id);
        }
    }
    pub fn set_tourism_departed(&mut self, id: PlayerId, value: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.tourism.departed = value;
            self.state.touch_player(id);
        }
    }
    pub fn change_tourism_departed(&mut self, id: PlayerId, delta: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.tourism.departed += delta;
            self.state.touch_player(id);
        }
    }
    pub fn add_tourism_location_records(
        &mut self,
        id: PlayerId,
        entries: &[(c6_core::PlotId, i32)],
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            for &(plot, amount) in entries {
                if let Some(location) = p.tourism.locations.iter_mut().find(|l| l.plot == plot) {
                    location.lifetime = location.lifetime.wrapping_add(amount);
                } else {
                    p.tourism
                        .locations
                        .push(crate::state::entities::TourismLocation {
                            plot,
                            lifetime: amount,
                            visitors: 0,
                        });
                }
            }
            self.state.touch_player(id);
        }
    }
    pub fn set_tourism_alliance(&mut self, id: PlayerId, q8: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.tourism.alliance_q8 = q8;
            self.state.touch_player(id);
        }
    }
    pub fn set_tourism_flow(
        &mut self,
        id: PlayerId,
        target: PlayerId,
        total: i64,
        flow: crate::state::entities::TourismFlow,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.cumulative_tourism[target.index()] = total;
            let n = p.cumulative_tourism.len();
            p.tourism.from.resize(n, Default::default());
            p.tourism.from[target.index()] = flow;
            self.state.touch_player(id);
        }
    }
    pub fn settle_tourism_visitors(
        &mut self,
        id: PlayerId,
        locations: i32,
        dominant: c6_core::BitMask64,
        visitors: i32,
        changed: &[(usize, Option<u32>)],
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            crate::progression::culture::locations::distribute(&mut p.tourism.locations, locations);
            let flips = c6_core::BitMask64(p.tourism.dominant_over.0 ^ dominant.0);
            p.tourism.dominant_over = dominant;
            p.tourism.last_visitors = visitors;
            let n = p.cumulative_tourism.len();
            if !changed.is_empty() {
                p.tourism.from.resize(n, Default::default());
                for &(i, timer) in changed {
                    p.tourism.from[i].turns_until_dominant = timer;
                }
            }
            for i in flips.iter_ones() {
                self.state.dominant_trade(id, PlayerId::from_index(i));
            }
            self.state.touch_player(id);
        }
    }
    pub fn spend_strategic_stock(&mut self, id: PlayerId, resource: ResourceKind, amount: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.strategic_stock[resource.index()] -= amount;
            self.state.touch_player(id);
        }
    }
    pub(crate) fn first_post_boost(&mut self, id: PlayerId, owner: PlayerId) -> bool {
        self.state
            .players
            .get_mut(id)
            .unwrap()
            .post_boosts
            .insert(owner.index())
    }
    pub fn record_trading_post_report(
        &mut self,
        id: PlayerId,
        city: CityId,
        plot: c6_core::PlotId,
    ) {
        if let Some(p) = self.state.players.get_mut(id)
            && !p.trading_post_reports.contains(&(city, plot))
        {
            p.trading_post_reports.push((city, plot));
            self.state.touch_player(id);
        }
    }

    pub(crate) fn set_free_city_threats(&mut self, id: PlayerId, units: Vec<c6_core::UnitId>) {
        self.state.players.get_mut(id).unwrap().free_city_threats = units;
        self.state.touch_player(id);
    }
    pub fn add_primary_regions(&mut self, id: PlayerId, regions: &[u16]) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.primary_regions.extend_from_slice(regions);
            self.state.touch_player(id);
        }
    }

    pub fn mark_player_revived(&mut self, id: PlayerId, revived: PlayerId) -> bool {
        let Some(p) = self.state.players.get_mut(id) else {
            return false;
        };
        if p.revived_players.contains(revived.index()) {
            return false;
        }
        p.revived_players.insert(revived.index());
        self.state.touch_player(id);
        true
    }

    pub fn transfer_strategic_stock(
        &mut self,
        from: PlayerId,
        to: PlayerId,
        resource: ResourceKind,
        amount: i32,
    ) {
        if let Some(p) = self.state.players.get_mut(from) {
            p.strategic_stock[resource.index()] =
                (p.strategic_stock[resource.index()] - amount).max(0);
            self.state.touch_player(from);
        }
        if let Some(p) = self.state.players.get_mut(to) {
            p.strategic_stock[resource.index()] += amount;
            self.state.touch_player(to);
        }
    }

    pub fn multiply_gold_balance_percent(&mut self, id: PlayerId, percent: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            let ticks = p.gold_precise() / crate::state::income::TICK;
            let adjusted =
                (ticks.saturating_mul(100 + i64::from(percent)) / 100).min(i64::from(i32::MAX));
            p.set_gold_precise(adjusted * crate::state::income::TICK);
            self.state.touch_player(id);
        }
    }

    pub fn set_gold(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_gold(value);
            self.state.touch_player(id);
        }
    }
    pub fn change_gold(&mut self, id: PlayerId, delta: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.change_gold(delta);
            self.state.touch_player(id);
        }
    }
    pub fn set_gold_precise(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_gold_precise(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_faith(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_faith(value);
            self.state.touch_player(id);
        }
    }
    pub fn change_faith(&mut self, id: PlayerId, delta: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.change_faith(delta);
            self.state.touch_player(id);
        }
    }
    pub fn set_faith_precise(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_faith_precise(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_lifetime_culture(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_lifetime_culture(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_lifetime_culture_precise(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_lifetime_culture_precise(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_treasury_income(
        &mut self,
        id: PlayerId,
        value: crate::state::income::TreasuryIncome,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_treasury_income(value);
            self.state.touch_player(id);
        }
    }
    pub fn change_diplomatic_favor(&mut self, id: PlayerId, delta: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.change_diplomatic_favor(delta);
            self.state.touch_player(id);
        }
    }
    pub fn change_diplomatic_victory_points(&mut self, id: PlayerId, delta: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.change_diplomatic_victory_points(delta);
            self.state.touch_player(id);
        }
    }
    pub fn set_envoys_available(&mut self, id: PlayerId, value: u16) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_envoys_available(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_governor_titles(&mut self, id: PlayerId, value: u8) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_governor_titles(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_human_difficulty(&mut self, id: PlayerId, value: Option<Difficulty>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_human_difficulty(value);
            self.state.refresh_unit_tables(id);
            self.state.touch_player(id);
        }
    }
    pub fn set_computer_difficulty(&mut self, id: PlayerId, value: Option<Difficulty>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_computer_difficulty(value);
            self.state.refresh_unit_tables(id);
            self.state.touch_player(id);
        }
    }
    pub fn set_current_tech(&mut self, id: PlayerId, value: Option<TechKind>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_current_tech(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_tech_queue(&mut self, id: PlayerId, value: &[TechKind]) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_tech_queue(value);
            self.state.touch_player(id);
        }
    }

    pub fn set_current_civic(&mut self, id: PlayerId, value: Option<CivicKind>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_current_civic(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_civic_queue(&mut self, id: PlayerId, value: &[CivicKind]) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_civic_queue(value);
            self.state.touch_player(id);
        }
    }

    pub fn set_government(&mut self, id: PlayerId, value: GovernmentKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            let previous = p.active_policies.clone();
            let old = Some(p.government);
            p.set_government(value);
            self.loadout_changed(id, previous, old);
        }
    }
    pub fn set_policy_slots(&mut self, id: PlayerId, value: &[crate::state::PolicyPlacement]) {
        if let Some(p) = self.state.players.get_mut(id) {
            let previous = p.active_policies.clone();
            p.set_policy_slots(value);
            self.loadout_changed(id, previous, None);
        }
    }
    pub fn set_additional_policy_slots(&mut self, id: PlayerId, value: Vec<PolicySlotKind>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_additional_policy_slots(value);
            self.state.touch_player(id);
        }
    }
    pub fn remove_policy(&mut self, id: PlayerId, position: usize) {
        if let Some(p) = self.state.players.get_mut(id) {
            let card = p.active_policies[position];
            p.remove_policy(position);
            self.policy_changed(id, card);
        }
    }
    pub fn enact_policy(&mut self, id: PlayerId, policy: PolicyKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.enact_policy(policy);
            self.state.touch_player(id);
        }
    }
    pub fn grant_plaza_title(&mut self, id: PlayerId, building: Option<c6_core::BuildingKind>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.grant_plaza_title(building);
            self.state.touch_player(id);
        }
    }
    pub fn remember_government(&mut self, id: PlayerId, tier: u8, government: GovernmentKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.remember_government(tier, government);
            self.state.touch_player(id);
        }
    }
    pub fn set_policy_adjacency(
        &mut self,
        id: PlayerId,
        city: CityId,
        card: PolicyKind,
        value: Option<i32>,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_policy_adjacency(city, card, value);
            self.state.local_income(city);
        }
    }
    pub fn change_reserved_resource(&mut self, id: PlayerId, resource: ResourceKind, delta: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.change_reserved_resource(resource, delta);
            self.state.touch_player(id);
        }
    }
    pub fn record_building_construction(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.record_building_construction();
            self.state.touch_player(id);
        }
    }
    pub fn record_wonder_construction(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.record_wonder_construction();
            self.state.touch_player(id);
        }
    }
    pub fn record_specialty_district(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.record_specialty_district();
            self.state.touch_player(id);
        }
    }
    pub fn record_project(&mut self, id: PlayerId, kind: c6_core::ProjectKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.record_project(kind);
            self.state.touch_player(id);
        }
    }
    pub fn record_training(&mut self, id: PlayerId, kind: c6_core::UnitKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.record_training(kind);
            self.state.touch_player(id);
        }
    }
    pub fn record_unit_production_rounding(
        &mut self,
        id: PlayerId,
        kind: c6_core::UnitKind,
        delta: i32,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.record_unit_production_rounding(kind, delta);
            self.state.touch_player(id);
        }
    }
    pub fn change_government(
        &mut self,
        id: PlayerId,
        government: GovernmentKind,
        turn: u32,
        pending: Option<crate::state::Anarchy>,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            let previous = p.active_policies.clone();
            let old = Some(p.government);
            p.change_government(government, turn, pending);
            self.loadout_changed(id, previous, old);
        }
    }
    pub fn set_tech_progress_precise(&mut self, id: PlayerId, index: usize, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_tech_progress_precise(index, value);
            self.state.touch_player(id);
        }
    }
    pub fn set_civic_progress_precise(&mut self, id: PlayerId, index: usize, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_civic_progress_precise(index, value);
            self.state.touch_player(id);
        }
    }
    pub fn set_science_overflow_precise(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_science_overflow_precise(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_culture_overflow_precise(&mut self, id: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_culture_overflow_precise(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_science_overflow(&mut self, id: PlayerId, value: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_science_overflow(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_culture_overflow(&mut self, id: PlayerId, value: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_culture_overflow(value);
            self.state.touch_player(id);
        }
    }

    pub fn set_active_policies(&mut self, id: PlayerId, policies: Vec<PolicyKind>) {
        if let Some(p) = self.state.players.get_mut(id) {
            let previous = p.active_policies.clone();
            *p.active_policies_mut() = policies;
            self.loadout_changed(id, previous, None);
        }
    }
    pub fn add_active_policy(&mut self, id: PlayerId, policy: PolicyKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.active_policies_mut().push(policy);
            self.policy_changed(id, policy);
        }
    }
    pub fn clear_active_policies(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            let previous = p.active_policies.clone();
            p.active_policies_mut().clear();
            self.loadout_changed(id, previous, None);
        }
    }
}

impl WorldMut<'_> {
    pub fn set_trade_capacity(&mut self, id: PlayerId, value: u8) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.trade_capacity = value;
            self.state.touch_player(id);
        }
    }
    pub fn add_trade_capacity(&mut self, id: PlayerId, value: u8) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.trade_capacity = p.trade_capacity.saturating_add(value);
            self.state.touch_player(id);
        }
    }
    pub fn set_policy_unlocked_this_turn(&mut self, id: PlayerId, value: bool) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.policy_unlocked_this_turn = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_district_discounts(&mut self, id: PlayerId, value: Option<c6_core::BitMask64>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.district_discounts = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_free_luxuries(&mut self, id: PlayerId, value: Vec<(ResourceKind, u8)>) {
        if let Some(p) = self.state.players.get_mut(id) {
            let previous = std::mem::replace(&mut p.free_luxuries, value);
            let mut resources = c6_core::BitMask64::EMPTY;
            for &(kind, _) in previous.iter().chain(&p.free_luxuries) {
                resources.insert(kind.index());
            }
            for i in resources.iter_ones() {
                self.state
                    .refresh_domestic(id, self.state.rules().resources[i].kind);
            }
            self.state.touch_player(id);
            self.runtime.changes.supply.0 |= self.state.supply_recipients(id).0;
        }
    }
    pub fn set_strategic_stock(&mut self, id: PlayerId, resource: ResourceKind, value: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.strategic_stock[resource.index()] = value;
            self.state.touch_player(id);
        }
    }
    pub fn change_strategic_stock(&mut self, id: PlayerId, resource: ResourceKind, delta: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            let n = &mut p.strategic_stock[resource.index()];
            *n = n.saturating_add(delta);
            self.state.touch_player(id);
        }
    }
    pub fn set_government_review(&mut self, id: PlayerId, value: crate::state::GovernmentReview) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.government_review = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_original_capital(&mut self, id: PlayerId, value: CityId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.original_capital = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_center_arrival(&mut self, id: PlayerId, value: c6_core::UnitId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.center_arrival = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_founding_grants(&mut self, id: PlayerId, value: c6_rules::FoundingGrants) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.founding_grants = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_military_strengths(
        &mut self,
        id: PlayerId,
        total: i32,
        air: i32,
        sea: i32,
        land: i32,
        without_gold: i32,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.military_strength = total;
            p.air_military_strength = air;
            p.naval_military_strength = sea;
            p.land_military_strength = land;
            p.military_strength_without_gold = without_gold;
            self.state.touch_player(id);
        }
    }
    pub fn record_military_strength(
        &mut self,
        id: PlayerId,
        bombard: i16,
        melee: i16,
        ranged: i16,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.highest_bombard_strength = p.highest_bombard_strength.max(bombard);
            p.highest_melee_strength = p.highest_melee_strength.max(melee);
            p.highest_ranged_strength = p.highest_ranged_strength.max(ranged);
            self.state.touch_player(id);
        }
    }
    pub fn set_envoys_considered(&mut self, id: PlayerId, value: bool) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.envoys_considered = value;
            self.state.touch_player(id);
        }
    }
    pub fn save_score(&mut self, id: PlayerId, turn: u32, score: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.save_score(turn, score);
            self.state.touch_player(id);
        }
    }
    pub fn record_favor_at_activation(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.record_favor_at_activation();
            self.state.touch_player(id);
        }
    }
    pub fn set_civic_agenda(&mut self, id: PlayerId, agenda: Option<c6_rules::RandomAgenda>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.civic_agenda = agenda;
            self.state.touch_player(id);
        }
    }
}

impl WorldMut<'_> {
    pub fn set_last_domestic_tourism(&mut self, id: PlayerId, value: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.tourism.last_domestic = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_cumulative_tourism(&mut self, id: PlayerId, other: PlayerId, value: i64) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.cumulative_tourism[other.index()] = value;
            self.state.touch_player(id);
        }
    }

    pub fn set_pending_civic_agenda(
        &mut self,
        id: PlayerId,
        agenda: Option<c6_rules::RandomAgenda>,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.pending_civic_agenda = agenda;
            self.state.touch_player(id);
        }
    }

    pub fn set_diplomatic_favor(&mut self, id: PlayerId, value: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.diplomatic_favor = value;
            self.state.touch_player(id);
        }
    }
}

impl WorldMut<'_> {
    pub fn increase_envoys(&mut self, id: PlayerId, count: u16) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_envoys_available(p.envoys_available.saturating_add(count));
            self.state.touch_player(id);
        }
    }
    pub fn set_religion_progress(
        &mut self,
        id: PlayerId,
        value: crate::state::religion::ReligionProgress,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.religion_progress = value;
            self.state.touch_player(id);
        }
    }
    pub fn add_governor_titles(&mut self, id: PlayerId, count: u8) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.set_governor_titles(p.governor_titles.saturating_add(count));
            self.state.touch_player(id);
        }
    }

    pub fn record_wonder_lost_plot(&mut self, id: PlayerId, plot: c6_core::PlotId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.wonders_lost_plots.push(plot);
            self.state.touch_player(id);
        }
    }
}

impl WorldMut<'_> {
    pub fn finish_tech(&mut self, id: PlayerId, kind: TechKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.finish_tech(kind);
            self.state.touch_player(id);
        }
    }

    pub fn grant_barbarian_tech(&mut self, id: PlayerId, kind: TechKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            if !p.has_tech(kind) {
                p.grant_barbarian_tech(kind);
                self.apply_unlocks(id, self.state.rules().unlocks.tech(kind));
            }
        }
    }
    pub fn record_village_reward(&mut self, id: PlayerId, category: c6_rules::villages::Category) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.village_history.record(category);
            self.state.touch_player(id);
        }
    }
}

impl WorldMut<'_> {
    pub fn clear_research_reports(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.research_reports.clear();
            self.state.touch_player(id);
        }
    }
    pub fn add_free_luxury(&mut self, id: PlayerId, resource: ResourceKind, count: u8) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.free_luxuries.push((resource, count));
            self.state.touch_player(id);
            self.state.refresh_domestic(id, resource);
            self.runtime.changes.supply.0 |= self.state.supply_recipients(id).0;
        }
    }

    pub fn add_training_report(
        &mut self,
        id: PlayerId,
        city: CityId,
        kind: c6_core::UnitKind,
        unit: c6_core::UnitId,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.training_reports.push((city, kind, unit));
            self.state.touch_player(id);
        }
    }
    pub fn set_agenda_yields(&mut self, id: PlayerId, value: [i64; 4]) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.agenda_yields_q8 = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_first_concert(
        &mut self,
        id: PlayerId,
        turn: Option<crate::state::works::FirstConcert>,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.tourism.first_concert = turn;
            self.state.touch_player(id);
        }
    }
    pub fn set_tourism_dominance(&mut self, id: PlayerId, target: PlayerId, dominant: bool) {
        if let Some(p) = self.state.players.get_mut(id) {
            if p.tourism.dominant_over.contains(target.index()) == dominant {
                return;
            }
            if dominant {
                p.tourism.dominant_over.insert(target.index());
            } else {
                p.tourism.dominant_over.remove(target.index());
            }
            self.state.dominant_trade(id, target);
            self.state.touch_player(id);
        }
    }
    pub(crate) fn record_loyalty_transfer(&mut self, from: PlayerId, to: PlayerId) {
        self.state
            .players
            .get_mut(from)
            .unwrap()
            .net_loyalty_transfers -= 1;
        self.state
            .players
            .get_mut(to)
            .unwrap()
            .net_loyalty_transfers += 1;
    }

    pub fn increment_emergencies_joined(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.emergencies_joined = p.emergencies_joined.saturating_add(1);
            self.state.touch_player(id);
        }
    }
    pub fn add_unit_type_unlock(&mut self, id: PlayerId, kind: c6_core::UnitKind) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.unique_units.insert(kind.index());
            self.state.touch_player(id);
        }
    }

    pub fn increment_improvements_built(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.improvements_built = p.improvements_built.saturating_add(1);
            self.state.touch_player(id);
        }
    }
    pub fn record_barbarian_kill(&mut self, id: PlayerId, required: u16) -> bool {
        let Some(p) = self.state.players.get_mut(id) else {
            return false;
        };
        p.barbarians_killed = p.barbarians_killed.saturating_add(1);
        let complete = p.barbarians_killed >= required;
        self.state.touch_player(id);
        complete
    }
}

impl WorldMut<'_> {
    pub fn consider_governors(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.consider_governors();
            self.state.touch_player(id);
        }
    }
    pub fn clear_turn_reports(&mut self, id: PlayerId) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.training_reports.clear();
            p.research_reports.clear();
            self.state.touch_player(id);
        }
    }
    pub fn apply_unit_unlocks(&mut self, id: PlayerId, unlocks: &[c6_rules::Unlock]) {
        if let Some(p) = self.state.players.get_mut(id) {
            for &u in unlocks {
                match u {
                    c6_rules::Unlock::Unit(k, _) => {
                        p.unique_units.insert(k.index());
                    }
                    c6_rules::Unlock::Building(k, _) => {
                        p.unique_buildings.insert(k.index());
                    }
                    c6_rules::Unlock::District(k, _) => {
                        p.unique_districts.insert(k.index());
                    }
                }
            }
            self.state.touch_player(id);
        }
    }
    pub fn set_captured_turn(&mut self, id: PlayerId, turn: Option<u32>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.city_captured_turn = turn;
            self.state.touch_player(id);
        }
    }
    pub fn set_liberated_turn(&mut self, id: PlayerId, turn: Option<u32>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.city_liberated_turn = turn;
            self.state.touch_player(id);
        }
    }
}

impl WorldMut<'_> {
    pub fn retain_specialty_requirement(
        &mut self,
        id: PlayerId,
        city: CityId,
        source: c6_rules::ModifierSource,
        threshold: u8,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.retain_specialty_requirement(city, source, threshold);
            self.state.local_income(city);
        }
    }
    pub fn change_influence_points(&mut self, id: PlayerId, delta: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.influence_points = p.influence_points.saturating_add(delta);
            self.state.touch_player(id);
        }
    }
    pub fn add_gold_spent_levying(&mut self, id: PlayerId, amount: i32) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.gold_spent_levying = p.gold_spent_levying.wrapping_add(amount);
            self.state.touch_player(id);
        }
    }

    pub fn set_luxury_allocations(&mut self, id: PlayerId, value: Vec<(CityId, ResourceKind)>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.luxury_allocations = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_allocation_resources(
        &mut self,
        id: PlayerId,
        value: Vec<crate::state::entities::AllocationResource>,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.allocation_resources = value;
            self.state.touch_player(id);
        }
    }
    pub fn set_last_policy_change(&mut self, id: PlayerId, turn: Option<u32>) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.last_policy_change = turn;
            self.state.touch_player(id);
        }
    }
}
impl WorldMut<'_> {
    pub(crate) fn name_band(&mut self, actor: PlayerId, unit: UnitId, name: String) {
        if name.is_empty() {
            return;
        }
        self.state
            .players
            .get_mut(actor)
            .unwrap()
            .tourism
            .bands
            .push(crate::state::works::Band {
                unit,
                name,
                level: 1,
                sales: 0,
                max_level: false,
                max_promotions: false,
                played: Vec::new(),
            });
        self.state.touch_player(actor);
    }
}

impl WorldMut<'_> {
    pub fn complete_tech(&mut self, id: PlayerId, value: TechKind) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .add_researched_tech(value);
        self.vote_tech(id, value);
        self.state.players.get_mut(id).unwrap().finish_tech(value);
        self.apply_unlocks(id, self.state.rules().unlocks.tech(value));
    }
    pub fn complete_civic(&mut self, id: PlayerId, value: CivicKind) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .add_researched_civic(value, 0);
        self.vote_civic(id, value);
        self.state.players.get_mut(id).unwrap().finish_civic(value);
        self.civic_effects(id, value);
    }

    pub fn extend_active_policies(
        &mut self,
        id: PlayerId,
        value: impl IntoIterator<Item = PolicyKind>,
    ) {
        let p = self.state.players.get_mut(id).expect("live player");
        let previous = p.active_policies.clone();
        p.active_policies_mut().extend(value);
        self.loadout_changed(id, previous, None);
    }

    pub fn set_city_state_identity(&mut self, id: PlayerId, value: Option<CityState>) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .city_state = value;
        self.roster_influence(id);
    }

    pub fn set_diplomatic_victory_points(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .diplomatic_victory_points = value;
        self.state.touch_player(id);
    }

    pub fn change_resource_stock(&mut self, id: PlayerId, kind: ResourceKind, value: i32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.strategic_stock[kind.index()] = p.strategic_stock[kind.index()].saturating_add(value);
        self.state.touch_player(id);
    }

    pub fn set_highest_melee_strength(&mut self, id: PlayerId, value: i16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .highest_melee_strength = value;
        self.state.touch_player(id);
    }
    pub fn set_highest_ranged_strength(&mut self, id: PlayerId, value: i16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .highest_ranged_strength = value;
        self.state.touch_player(id);
    }
    pub fn set_military_strength_without_gold(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .military_strength_without_gold = value;
        self.state.touch_player(id);
    }

    pub fn set_start_plot(&mut self, id: PlayerId, value: Option<c6_core::PlotId>) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .start_plot = value;
        self.state.touch_player(id);
    }
    pub fn grant_unique_unit_index(&mut self, id: PlayerId, index: usize) -> bool {
        let inserted = self
            .state
            .players
            .get_mut(id)
            .expect("live player")
            .unique_units
            .insert(index);
        self.state.touch_player(id);
        inserted
    }
    pub fn set_unique_district_index(&mut self, id: PlayerId, index: usize, value: bool) {
        let p = self.state.players.get_mut(id).expect("live player");
        if value {
            p.unique_districts.insert(index)
        } else {
            p.unique_districts.remove(index)
        };
        self.state.touch_player(id);
    }
    pub fn set_unique_building_index(&mut self, id: PlayerId, index: usize, value: bool) {
        let p = self.state.players.get_mut(id).expect("live player");
        if value {
            p.unique_buildings.insert(index)
        } else {
            p.unique_buildings.remove(index)
        };
        self.state.touch_player(id);
    }
    pub fn reveal_resource(&mut self, id: PlayerId, kind: ResourceKind) -> bool {
        let inserted = self
            .state
            .players
            .get_mut(id)
            .expect("live player")
            .revealed_resources
            .insert(kind.index());
        if inserted {
            self.revealed_deposits(id, c6_core::BitMask64::bit(kind.index()));
        }
        inserted
    }

    pub fn set_expedition_distance(&mut self, id: PlayerId, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .space
            .expedition_distance = value;
        self.state.touch_player(id);
    }
    pub fn set_lagrange_lasers(&mut self, id: PlayerId, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .space
            .lagrange_lasers = value;
        self.state.touch_player(id);
    }
    pub fn save_player_score(&mut self, id: PlayerId, turn: u32, score: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .save_score(turn, score);
        self.state.touch_player(id);
    }

    pub fn enable_tech_boost(&mut self, id: PlayerId, index: usize) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tech_boosts
            .insert(index);
        self.state.touch_player(id);
    }

    pub fn set_launched_inquisition(&mut self, id: PlayerId, value: bool) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .launched_inquisition = value;
        self.state.touch_player(id);
    }

    pub fn set_tech_progress(&mut self, id: PlayerId, index: usize, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tech_progress[index] = value;
        self.state.touch_player(id);
    }
    pub fn set_civic_progress(&mut self, id: PlayerId, index: usize, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .civic_progress[index] = value;
        self.state.touch_player(id);
    }

    pub fn set_tourism_flow_visitors(&mut self, id: PlayerId, target: PlayerId, value: i32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.tourism.from.resize(
            p.tourism.from.len().max(target.index() + 1),
            Default::default(),
        );
        p.tourism.from[target.index()].visitors = value;
        self.state.touch_player(id);
    }
    pub fn set_influence_points(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .influence_points = value;
        self.state.touch_player(id);
    }

    pub fn set_government_legacy_index(&mut self, id: PlayerId, index: usize, value: bool) -> bool {
        let p = self.state.players.get_mut(id).expect("live player");
        let changed = if value {
            p.government_legacies.insert(index)
        } else {
            p.government_legacies.remove(index)
        };
        self.state.touch_player(id);
        changed
    }

    pub fn set_barbarians_killed(&mut self, id: PlayerId, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .barbarians_killed = value;
        self.state.touch_player(id);
    }
    pub fn set_gp_fractions(&mut self, id: PlayerId, value: crate::state::great_people::Fractions) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .gp_fractions = value;
        self.state.touch_player(id);
    }
    pub fn set_arsenal_weapon(&mut self, id: PlayerId, index: usize, value: u16) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .arsenal
            .weapons[index] = value;
        self.state.touch_player(id);
    }
    pub fn change_repeated_techs(&mut self, id: PlayerId, value: u32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.repeated_techs = p.repeated_techs.saturating_add(value);
        self.state.touch_player(id);
    }
    pub fn change_repeated_civics(&mut self, id: PlayerId, value: u32) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.repeated_civics = p.repeated_civics.saturating_add(value);
        self.state.touch_player(id);
    }
    pub fn change_cumulative_tourism(&mut self, id: PlayerId, target: PlayerId, value: i64) {
        let p = self.state.players.get_mut(id).expect("live player");
        p.cumulative_tourism
            .resize(p.cumulative_tourism.len().max(target.index() + 1), 0);
        p.cumulative_tourism[target.index()] =
            p.cumulative_tourism[target.index()].saturating_add(value);
        self.state.touch_player(id);
    }

    pub fn set_revived_player_index(&mut self, id: PlayerId, index: usize, value: bool) {
        let p = self.state.players.get_mut(id).expect("live player");
        if value {
            p.revived_players.insert(index)
        } else {
            p.revived_players.remove(index)
        };
        self.state.touch_player(id);
    }
    pub fn add_power_fuel(&mut self, id: PlayerId, value: (ResourceKind, i32)) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .power_fuel
            .push(value);
        self.state.touch_player(id);
    }

    pub fn record_promotion(&mut self, id: PlayerId, value: (c6_core::PromotionKind, u32)) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .promotion_history
            .push(value);
        self.state.touch_player(id);
    }
    pub fn resize_tourism_flows(
        &mut self,
        id: PlayerId,
        len: usize,
        value: crate::state::works::TourismFlow,
    ) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .tourism
            .from
            .resize(len, value);
        self.state.touch_player(id);
    }

    pub fn clear_strategic_stock(&mut self, id: PlayerId) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .strategic_stock
            .fill(0);
        self.state.touch_player(id);
    }
    pub fn fill_strategic_stock(&mut self, id: PlayerId, value: i32) {
        self.state
            .players
            .get_mut(id)
            .expect("live player")
            .strategic_stock
            .fill(value);
        self.state.touch_player(id);
    }
}

impl WorldMut<'_> {
    pub fn set_weapon_counts(&mut self, player: PlayerId, counts: [u16; 2]) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapons = counts;
        }
    }
    pub fn set_weapon_program(
        &mut self,
        player: PlayerId,
        device: c6_rules::Device,
        enabled: bool,
    ) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapon_programs[device as usize] = enabled;
        }
    }

    pub fn consume_weapon(&mut self, player: PlayerId, device: c6_rules::Device) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapons[device as usize] =
                p.arsenal.weapons[device as usize].saturating_sub(1);
        }
    }
    pub fn grant_weapon(&mut self, player: PlayerId, device: c6_rules::Device) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapons[device as usize] =
                p.arsenal.weapons[device as usize].saturating_add(1);
        }
    }
    pub fn unlock_weapon_program(&mut self, player: PlayerId, device: c6_rules::Device) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapon_programs[device as usize] = true;
        }
    }
    pub fn add_nuclear_city_hits(&mut self, player: PlayerId, hits: u32) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.city_hits += hits;
        }
    }
}

impl WorldMut<'_> {
    pub fn set_research_ballot(
        &mut self,
        id: PlayerId,
        ballot: Box<crate::state::research::Ballot>,
    ) {
        if let Some(p) = self.state.players.get_mut(id) {
            p.research_ballot = Some(ballot);
            self.state.touch_player(id);
        }
    }
    fn votes(&self, id: PlayerId) -> bool {
        use crate::state::PlayerKind::*;
        !self.state.external_controller(id)
            && self.state.players.get(id).is_some_and(|p| {
                p.alive && (p.kind == FreeCities || p.kind == CityState && !p.cities.is_empty())
            })
    }

    fn vote_tech(&mut self, id: PlayerId, done: TechKind) {
        if !self.votes(id) {
            return;
        }
        let p = self.state.players.get_mut(id).unwrap();
        let known = p.techs;
        let mut ballot = p.research_ballot.take();
        let r = self.state.rules();
        let legal = |d: &c6_rules::TechDef| {
            (d.era != c6_rules::Era::Future || self.state.research().is_some())
                && self.state.technology_node(d).available(known, d.repeatable)
        };
        let mut next = None;
        if let Some(b) = &mut ballot {
            if let Some(e) = b.technology(known, done)
                && let Some(d) = r.techs.get(e.next).filter(|d| legal(d))
            {
                b.target = Some(r.techs[e.id].kind);
                next = Some(d.kind);
            }
        }
        if next.is_none()
            && ballot
                .as_ref()
                .and_then(|b| b.target)
                .is_none_or(|t| known.contains(t.index()))
        {
            let mut choices = r
                .techs
                .iter()
                .filter(|d| legal(d) && !known.contains(d.kind.index()))
                .collect::<Vec<_>>();
            choices.sort_unstable_by_key(|d| d.collection_index);
            if !choices.is_empty() {
                next = Some(choices[self.draw_gameplay_index(choices.len())].kind);
                if let Some(b) = &mut ballot {
                    b.target = None;
                }
            }
        }
        self.state.players.get_mut(id).unwrap().research_ballot = ballot;
        if next.is_some() {
            self.set_current_tech(id, next);
        }
    }
    fn vote_civic(&mut self, id: PlayerId, done: CivicKind) {
        if !self.votes(id) {
            return;
        }
        let p = self.state.players.get(id).unwrap();
        let known = p.civics;
        let r = self.state.rules();
        let legal = |d: &c6_rules::CivicDef| {
            (d.era != c6_rules::Era::Future || self.state.research().is_some())
                && self.state.civic_node(d).available(known, d.repeatable)
        };
        let mut queue = p.civic_queue().collect::<Vec<_>>();
        let next = if let Some(d) = p
            .research_ballot
            .as_ref()
            .and_then(|b| b.civic(done))
            .and_then(|i| r.civics.get(i))
            .filter(|d| legal(d))
        {
            d.kind
        } else {
            let mut choices = r
                .civics
                .iter()
                .filter(|d| legal(d) && !known.contains(d.kind.index()))
                .collect::<Vec<_>>();
            if choices.is_empty() {
                return;
            }
            choices.sort_unstable_by_key(|d| d.collection_index);
            choices[self.draw_gameplay_index(choices.len())].kind
        };
        queue.push(next);
        self.set_civic_queue(id, &queue);
    }
}
