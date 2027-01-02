use super::WorldMut;
use c6_core::EntityId;
use c6_core::{BitMask64, BitMask128, CityId, CivicKind, PlayerId, PlotId, TechKind};
use c6_rules::modifier::CityChange;
use c6_rules::{Age, Dedication, Era, GovernorKind, GovernorPromotion, Leader};
impl WorldMut<'_> {
    pub(super) fn civic_effects(&mut self, id: PlayerId, civic: CivicKind) {
        self.apply_unlocks(id, self.state.rules().unlocks.civic(civic));
        if civic == CivicKind::NaturalHistory {
            for city in self.state.players.get(id).unwrap().cities.clone() {
                if self.state.land_income(city).capped > 1 {
                    self.state.local_income(city);
                }
            }
        }
        let p = self.state.players.get(id).unwrap();
        let early = self
            .state
            .rules()
            .leader(p.leader)
            .and_then(|l| l.forest_planting_unlock);
        // Both planting unlocks affect the same old-growth woods.
        if self.state.rules().forest_planting != Some(civic) && early != Some(civic) {
            return;
        }
        let b = self.board();
        let plots = p
            .cities
            .iter()
            .filter_map(|&c| self.state.cities.get(c))
            .flat_map(|c| c.territory.iter().copied())
            .filter(|&plot| {
                b.feature(plot) == c6_rules::Feature::Woods && !b.has_feature_been_added(plot)
            })
            .collect();
        self.state.refresh_territory(plots, &[]);
    }

    pub(super) fn apply_unlocks(&mut self, id: PlayerId, row: &c6_rules::ResearchUnlocks) {
        if row.player_modifiers || row.plot_modifiers {
            self.state.player_effects_changed(id, CityChange::Research);
        } else {
            self.state.touch_player(id);
        }
        if row.unit_modifiers {
            self.state.unit_effects_changed(id, CityChange::Research);
            self.include_movement_classes(id);
        }
        if row.city_modifiers
            || row.plot_modifiers
            || !row.improvement_yields.is_empty()
            || !row.adjacent_yields.is_empty()
        {
            let cities = self.state.players.get(id).unwrap().cities.clone();
            if row.city_modifiers || row.plot_modifiers {
                self.state
                    .city_effects_changed(&cities, CityChange::Research);
            }
            for city in cities {
                if row.plot_modifiers {
                    self.state.owned_yields(&[city]);
                    continue;
                }
                let b = self.board();
                let mut plots = Vec::new();
                if !row.improvement_yields.is_empty() || !row.adjacent_yields.is_empty() {
                    for &p in &self.state.cities.get(city).unwrap().territory {
                        if b.improvement(p)
                            .is_some_and(|k| row.improvement_yields.contains(k.index()))
                            || !row.adjacent_yields.is_empty()
                                && b.geometry()
                                    .neighbors_raw(p)
                                    .into_iter()
                                    .filter_map(PlotId::into_option)
                                    .any(|n| {
                                        b.owner(n) == Some(id)
                                            && b.improvement(n).is_some_and(|k| {
                                                row.adjacent_yields.contains(k.index())
                                            })
                                    })
                        {
                            plots.push(p);
                        }
                    }
                }
                if row.city_modifiers {
                    self.state.tile_output(&plots);
                    self.state.reprice_structures(city);
                } else if !plots.is_empty() {
                    self.state.plot_income(plots.into_iter(), &[], false, false);
                }
            }
        }
        if !row.reveals.is_empty() {
            self.revealed_deposits(id, row.reveals);
        }
        // Peter compares distinct techs and civics with each major partner.
        self.state.reprice_routes(|a, b| {
            a.leader == Some(Leader::Peter)
                && a.id != b.id
                && b.kind == crate::state::PlayerKind::Major
                && (a.id == id || b.id == id)
        });
    }

    pub(super) fn revealed_deposits(&mut self, player: PlayerId, reveals: BitMask64) {
        for i in 0..self.state.players.slot_count() {
            let id = PlayerId::from_index(i);
            if id != player && self.state.supplying_patron(id) != Some(player) {
                continue;
            }
            if reveals.iter_ones().any(|k| {
                self.state.rules().resources[k].class != c6_rules::ResourceClass::Strategic
            }) {
                self.runtime.changes.supply.0 |= self.state.supply_recipients(id).0;
            }
            for k in reveals.iter_ones() {
                self.state
                    .refresh_domestic(id, self.state.rules().resources[k].kind);
            }
            for city in self.state.players.get(id).unwrap().cities.clone() {
                let b = self.board();
                let revealed = |p| b.resource(p).is_some_and(|k| reveals.contains(k.index()));
                let mut plots = Vec::new();
                let mut local = false;
                for &p in &self.state.cities.get(city).unwrap().territory {
                    if revealed(p) {
                        local = true;
                    } else if !b
                        .geometry()
                        .neighbors_raw(p)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                        .any(revealed)
                    {
                        continue;
                    }
                    plots.push(p);
                }
                if !plots.is_empty() {
                    self.state.tile_output(&plots);
                    self.state.reprice_structures(city);
                } else if crate::modifiers::resource_plots(
                    self.state,
                    self.cities().get(city).unwrap(),
                )
                .any(|p| revealed(p) && b.improvement(p).is_some())
                {
                    // An improved foreign deposit can share the local city ID.
                    self.state.reprice_structures(city);
                }
                if local {
                    self.state.refresh_city_trade(city);
                }
            }
        }
    }

    pub fn set_techs(&mut self, player: PlayerId, known: BitMask128) {
        let rules = self.state.rules();
        if let Some(p) = self.state.players.get_mut(player) {
            let changed = BitMask128(p.facts.techs.0 ^ known.0);
            p.set_techs(known);
            for i in changed.iter_ones().take_while(|&i| i < rules.techs.len()) {
                self.apply_unlocks(player, rules.unlocks.tech(rules.techs[i].kind));
            }
        }
    }

    pub(crate) fn research_visibility(&mut self, player: PlayerId) {
        self.state.diplomacy.research_visibility(player);
    }
    pub fn grant_tech(&mut self, player: PlayerId, tech: TechKind) -> bool {
        let Some(p) = self.state.players.get_mut(player) else {
            return false;
        };
        let changed = p.facts.techs.insert(tech.index());
        if changed {
            self.research_visibility(player);
            self.apply_unlocks(player, self.state.rules().unlocks.tech(tech));
        }
        changed
    }

    pub fn set_civics(&mut self, player: PlayerId, known: BitMask128) {
        let rules = self.state.rules();
        if let Some(p) = self.state.players.get_mut(player) {
            let changed = BitMask128(p.facts.civics.0 ^ known.0);
            p.set_civics(known);
            for i in changed.iter_ones().take_while(|&i| i < rules.civics.len()) {
                self.civic_effects(player, rules.civics[i].kind);
            }
        }
    }

    pub fn grant_civic(&mut self, player: PlayerId, civic: CivicKind) -> bool {
        let Some(p) = self.state.players.get_mut(player) else {
            return false;
        };
        let changed = p.facts.civics.insert(civic.index());
        if changed {
            self.civic_effects(player, civic);
        }
        changed
    }

    pub fn set_era(&mut self, player: PlayerId, era: Era) {
        if let Some(p) = self.state.players.get_mut(player) {
            let previous = std::mem::replace(&mut p.facts.era, era);
            // Nihang rank eligibility follows the owner's era instead of the unit definition.
            if previous != era {
                for id in p.units.clone() {
                    let u = self.unit(id);
                    if self.state.rules().unit(u.kind).promotion_class
                        == c6_rules::UnitClass::Nihang
                    {
                        let group =
                            crate::progression::great_people::military::CommandGroup::for_unit(
                                self.state, u,
                            );
                        self.state.unit_effects_mut(id).command = group;
                    }
                }
            }
            self.state.touch_player(player);
            if (previous >= Era::Industrial) != (era >= Era::Industrial)
                && self
                    .state
                    .has_city_state_bonus(player, c6_rules::CityState::Auckland)
            {
                self.auckland_coast(player);
            }
        }
    }

    pub fn set_leader(&mut self, player: PlayerId, leader: Option<Leader>) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.leader = leader;
            for &id in &p.cities {
                self.state.cities.get_mut(id).unwrap().extra_palace_slots =
                    if leader == Some(Leader::Mvemba) { 4 } else { 0 };
            }
            self.configure_empire_tables(player);
            self.state.empire_pressure(player);
            let cities = self.state.players.get(player).unwrap().cities.clone();
            self.state.owned_yields(&cities);
            self.state.player_trade(player);
        }
    }

    pub fn set_capital(&mut self, player: PlayerId, city: CityId) {
        if let Some(p) = self.state.players.get_mut(player) {
            let old = std::mem::replace(&mut p.facts.capital, city);
            if p.leader == Some(Leader::LadySixSky) && old != city {
                self.state.player_output(player);
            }
            self.state.capital_pressure(player, old, city);
            self.state.envoy_thresholds(player);
            for id in [old, city] {
                if id.is_some() {
                    self.state.local_income(id);
                    self.state.refresh_city_trade(id);
                }
            }
        }
    }

    pub fn set_pantheon(&mut self, player: PlayerId, belief: Option<c6_core::BeliefId>) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.pantheon = belief;
            self.empire_effects_changed(player, CityChange::Religion);
            let cities = self.state.players.get(player).unwrap().cities.clone();
            self.state.owned_yields(&cities);
            self.state.player_trade(player);
        }
    }

    pub fn set_religion(&mut self, player: PlayerId, religion: Option<c6_core::ReligionId>) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.religion = religion;
            self.empire_effects_changed(player, CityChange::Religion);
            self.state.player_trade(player);
        }
    }

    fn age_bonuses(&mut self, player: PlayerId) {
        self.state.empire_pressure(player);
        self.empire_effects_changed(player, CityChange::Age);
        self.empire_income(player);
        self.state.player_trade(player);
    }

    pub fn set_age(&mut self, player: PlayerId, age: Age) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let old = p.facts.ages.age;
        p.facts.ages.age = age;
        if old != age {
            self.age_bonuses(player);
            self.refresh_age_opinions(player);
        }
    }

    pub fn change_era_score(&mut self, player: PlayerId, delta: u32) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.era_score = p.facts.ages.era_score.saturating_add(delta);
            self.state.touch_player(player);
        }
    }

    pub fn remove_civic(&mut self, player: PlayerId, civic: CivicKind) -> bool {
        let Some(p) = self.state.players.get_mut(player) else {
            return false;
        };
        let changed = p.facts.civics.remove(civic.index());
        if changed {
            self.civic_effects(player, civic);
        }
        changed
    }

    pub fn set_era_score(&mut self, player: PlayerId, score: u32) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.era_score = score;
            self.state.touch_player(player);
        }
    }

    pub fn set_dedication(&mut self, player: PlayerId, dedication: Dedication) {
        if let Some(p) = self.state.players.get_mut(player) {
            if !p.facts.ages.dedications.contains(dedication as usize) {
                p.facts.ages.dedications.push(dedication);
                self.age_bonuses(player);
            }
        }
    }

    pub fn clear_dedications(&mut self, player: PlayerId) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.dedications = Default::default();
            self.age_bonuses(player);
        }
    }

    pub fn set_era_start_shift(&mut self, player: PlayerId, shift: i32) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.era_start_shift = shift;
            self.state.touch_player(player);
        }
    }

    pub fn set_age_threshold_adjustment(&mut self, player: PlayerId, adjustment: i16) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.age_threshold_adjustment = adjustment;
            self.state.touch_player(player);
        }
    }

    pub fn set_dedication_choices(&mut self, player: PlayerId, choices: u8) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.dedication_choices = choices;
            self.state.touch_player(player);
        }
    }

    pub fn choose_dedication(&mut self, player: PlayerId, dedication: Dedication) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.dedications.push(dedication);
            p.facts.ages.dedication_choices = p.facts.ages.dedication_choices.saturating_sub(1);
            self.age_bonuses(player);
        }
    }

    pub fn snapshot_era_scores(&mut self, player: PlayerId) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.previous_scores = [p.facts.ages.scores(), p.facts.ages.previous_scores[0]];
            self.state.touch_player(player);
        }
    }

    pub fn advance_player_age(&mut self, player: PlayerId, age: Age, cities: usize, choices: u8) {
        if let Some(p) = self.state.players.get_mut(player) {
            let old = p.facts.ages.age;
            let a = &mut p.facts.ages;
            a.era_start_shift = cities.saturating_sub(1) as i32;
            a.age = age;
            a.era_start_score = a.previous_scores[0].total;
            a.age_threshold_adjustment += match age {
                Age::Dark => -5,
                Age::Golden | Age::Heroic => 5,
                Age::Normal => 0,
            };
            a.dedications = Default::default();
            a.dedication_choices = choices.min(if age == Age::Heroic { 3 } else { 1 });
            self.age_bonuses(player);
            if old != age {
                self.refresh_age_opinions(player);
            }
        }
    }

    pub fn end_player_age(&mut self, player: PlayerId) {
        if let Some(p) = self.state.players.get_mut(player) {
            let old = p.facts.ages.age;
            p.facts.ages.dedications = Default::default();
            p.facts.ages.age = Age::Normal;
            self.age_bonuses(player);
            if old != Age::Normal {
                self.refresh_age_opinions(player);
            }
        }
    }

    pub fn record_park_created(&mut self, player: PlayerId) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.facts.ages.has_created_park = true;
            self.state.touch_player(player);
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct GovernorPosting {
    posts: [(CityId, bool, u8); GovernorKind::COUNT],
    renewable: Option<CityId>,
    growth: Option<CityId>,
    protected: Option<CityId>,
    ambassador: Option<(CityId, i32, u8)>,
}

impl WorldMut<'_> {
    pub(super) fn governor_posting(&self, player: PlayerId) -> Option<GovernorPosting> {
        let p = self.state.players.get(player)?;
        use GovernorPromotion::{Affluence, CitadelOfGod, ForeignInvestor, SurplusLogistics};

        let growth_city = p.facts.governor_assignments[SurplusLogistics.governor() as usize];
        let protected_city = p.facts.governor_assignments[CitadelOfGod.governor() as usize];
        let imports = p.facts.governors.earned[GovernorKind::Amani as usize]
            & (Affluence.bit() | ForeignInvestor.bit());
        Some(GovernorPosting {
            posts: GovernorKind::ALL.map(|g| {
                let i = g as usize;
                (
                    p.governor_assignments[i],
                    p.is_established(g),
                    p.governors.earned[i],
                )
            }),
            renewable: crate::economy::power::renewable_host(self, player),
            growth: p
                .has_established_promotion(growth_city, SurplusLogistics)
                .then_some(growth_city),
            protected: p
                .has_established_promotion(protected_city, CitadelOfGod)
                .then_some(protected_city),
            ambassador: p
                .ambassador()
                .map(|(city, multiplier)| (city, multiplier, imports)),
        })
    }

    pub(super) fn finish_governor_change(
        &mut self,
        player: PlayerId,
        before: GovernorPosting,
    ) -> bool {
        let Some(after) = self.governor_posting(player) else {
            return false;
        };
        if before.posts != after.posts {
            self.state
                .derived
                .pressure_titles(self.state.players.get(player).unwrap());
        }
        let hosts = [before.ambassador, after.ambassador].map(|posting| {
            let (city, ..) = posting?;
            let owner = self.state.cities.get(city)?.owner;
            (owner != player).then_some(owner)
        });
        if before.ambassador != after.ambassador {
            for host in hosts.into_iter().flatten() {
                self.state.update_envoy_lead(host);
            }
        }
        let ibrahim = GovernorKind::Ibrahim as usize;
        let (site, established, _) = before.posts[ibrahim];
        if established
            && (after.posts[ibrahim].0 != site || !after.posts[ibrahim].1)
            && self.state.cities().get(site).is_some()
        {
            self.adjust_military_rounding(site, -1);
        }
        // XP2 floors each signed Q8 change. Removing a 20% or 30%
        // governor bonus subtracts one more tick than its grant added.
        use GovernorPromotion::{ArmsRaceProponent, SpaceInitiative, ZoningCommissioner};
        for promotion in [ZoningCommissioner, ArmsRaceProponent, SpaceInitiative] {
            let posting = |g: &GovernorPosting| {
                let (city, established, earned) = g.posts[promotion.governor() as usize];
                (established && earned & promotion.bit() != 0).then_some(city)
            };
            if let Some(city) = posting(&before)
                && posting(&after) != Some(city)
                && let Some(c) = self.state.cities.get_mut(city)
            {
                match promotion {
                    ArmsRaceProponent => c.project_rounding.weapons -= 1,
                    SpaceInitiative => c.project_rounding.space -= 1,
                    _ => c.construction_rounding.all_districts -= 1,
                }
                self.state.touch_city(city);
            }
        }
        let lost_growth = before.growth.filter(|city| after.growth != Some(*city));
        let lost_protection = before
            .protected
            .filter(|city| after.protected != Some(*city));
        let merchant = GovernorPromotion::RenewableEnergy.governor() as usize;
        let merchant_post = before.posts[merchant].0;
        let merchant_moved = merchant_post != after.posts[merchant].0;
        if merchant_moved
            && self
                .state
                .cities
                .get(merchant_post)
                .is_some_and(|c| !c.pending_renewables.is_empty())
        {
            if let Some(c) = self.state.cities.get_mut(merchant_post) {
                c.pending_renewables.clear();
            }
        }
        if let Some(city) = lost_protection
            && self
                .state
                .cities
                .get(city)
                .is_some_and(|c| c.inherited_religion.protected)
        {
            if let Some(c) = self.state.cities.get_mut(city) {
                c.inherited_religion.protected = false;
            }
        }
        if let Some(city) = lost_growth {
            if let Some(c) = self.state.cities.get_mut(city) {
                c.growth_rounding_q8 -= 1;
            }
        }
        self.state.touch_player(player);
        // ChangeFeatureNoImprovementAppealModifier changes the governor,
        // not the appeal already recorded on each plot. Gold changes now.
        let forestry = |g: &GovernorPosting| {
            let (city, established, earned) = g.posts[GovernorKind::Reyna as usize];
            (established && earned & GovernorPromotion::ForestryManagement.bit() != 0)
                .then_some(city)
        };
        if forestry(&before) != forestry(&after) {
            for site in [forestry(&before), forestry(&after)].into_iter().flatten() {
                self.state.preserve_city_appeal(site);
            }
        }
        for (index, (old, new)) in before.posts.into_iter().zip(after.posts).enumerate() {
            if old == new {
                continue;
            }
            for site in [Some(old.0), (old.0 != new.0).then_some(new.0)]
                .into_iter()
                .flatten()
            {
                if self
                    .state
                    .cities
                    .get(site)
                    .is_some_and(|c| c.owner == player || index == ibrahim)
                {
                    self.state
                        .city_effects_changed(&[site], CityChange::Governor);
                    // Only Liang's improvements and Reyna's forestry and
                    // renewable grants change individual plot output.
                    let changed = |title: GovernorPromotion| {
                        let active = |(at, established, earned): (CityId, bool, u8)| {
                            at == site && established && earned & title.bit() != 0
                        };
                        index == title.governor() as usize && active(old) != active(new)
                    };
                    let forest = changed(GovernorPromotion::ForestryManagement);
                    let energy = changed(GovernorPromotion::RenewableEnergy);
                    if forest || energy || index == GovernorKind::Liang as usize {
                        let board = self.board();
                        let plots: Vec<_> = self
                            .state
                            .cities
                            .get(site)
                            .unwrap()
                            .territory
                            .iter()
                            .copied()
                            .filter(|&p| {
                                if let Some(kind) = board.improvement(p) {
                                    let def = self.rules().improvement(kind);
                                    (energy && def.renewable_power > 0)
                                        || def.governor.is_some_and(|(title, _)| changed(title))
                                } else {
                                    forest && board.has_feature(p)
                                }
                            })
                            .collect();
                        self.state.tile_output(&plots);
                    }
                    self.state.reprice_structures(site);
                    self.state.refresh_city_trade(site);
                }
            }
        }
        if before.renewable != after.renewable {
            for id in [before.renewable, after.renewable].into_iter().flatten() {
                crate::economy::power::free_source_changed(self, id);
                self.state.regional_power(id);
            }
        }
        if before.ambassador == after.ambassador {
            return false;
        }
        let mut previous = None;
        for owner in hosts.into_iter().flatten() {
            if previous != Some(owner) {
                self.state.waypoints.clear();
                self.runtime
                    .changes
                    .diplomacy_changed(&mut self.state.derived, player, owner);
                previous = Some(owner);
                self.influence_changed(player, owner);
            }
        }
        true
    }

    pub fn set_governor_assignment(
        &mut self,
        player: PlayerId,
        governor: GovernorKind,
        city: CityId,
    ) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        self.state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governor_assignments[governor as usize] = city;
        self.finish_governor_change(player, before);
    }

    pub fn set_governor_earned(&mut self, player: PlayerId, governor: GovernorKind, earned: u8) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        self.state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governors
            .earned[governor as usize] = earned;
        self.finish_governor_change(player, before);
    }

    pub fn set_governor_promotion(
        &mut self,
        player: PlayerId,
        governor: GovernorKind,
        promotion: GovernorPromotion,
        enabled: bool,
    ) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        let bits = &mut self
            .state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governors
            .earned[governor as usize];
        if enabled {
            *bits |= promotion.bit();
        } else {
            *bits &= !promotion.bit();
        }
        self.finish_governor_change(player, before);
    }

    pub fn add_governor_earned_bits(&mut self, player: PlayerId, governor: GovernorKind, bits: u8) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        self.state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governors
            .earned[governor as usize] |= bits;
        self.finish_governor_change(player, before);
    }

    pub fn add_governor_site(
        &mut self,
        player: PlayerId,
        governor: GovernorKind,
        city: CityId,
        turns: u8,
    ) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        self.state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governors
            .sites
            .push((governor, city, turns));
        self.finish_governor_change(player, before);
    }

    pub fn ensure_governor_site(
        &mut self,
        player: PlayerId,
        governor: GovernorKind,
        city: CityId,
        turns: u8,
    ) {
        if self.state.players.get(player).is_some_and(|p| {
            p.facts
                .governors
                .sites
                .iter()
                .any(|site| site.0 == governor)
        }) {
            return;
        }
        self.add_governor_site(player, governor, city, turns);
    }

    pub fn set_governor_site_turns(&mut self, player: PlayerId, governor: GovernorKind, turns: u8) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        if let Some(site) = self
            .state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governors
            .sites
            .iter_mut()
            .find(|site| site.0 == governor)
        {
            site.2 = turns;
        }
        self.finish_governor_change(player, before);
    }

    pub fn set_first_governor_site_turns(&mut self, player: PlayerId, turns: u8) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        if let Some(site) = self
            .state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governors
            .sites
            .first_mut()
        {
            site.2 = turns;
        }
        self.finish_governor_change(player, before);
    }

    pub fn set_governor_neutralized(
        &mut self,
        player: PlayerId,
        governor: GovernorKind,
        turns: u8,
    ) {
        let Some(before) = self.governor_posting(player) else {
            return;
        };
        self.state
            .players
            .get_mut(player)
            .unwrap()
            .facts
            .governors
            .neutralized[governor as usize] = turns;
        self.finish_governor_change(player, before);
    }
}
