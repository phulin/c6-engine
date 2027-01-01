use super::*;
use crate::state::ProductionItem as Item;
impl Evaluation<'_> {
    fn unit_definition(&self) -> Option<&c6_rules::UnitDef> {
        let kind = self.target.or_else(|| self.unit.map(|u| u.kind))?;
        Some(self.state.rules().unit(kind))
    }
    pub(super) fn city_state_player(&self) -> Option<bool> {
        Some(self.player?.kind == PlayerKind::CityState)
    }
    pub(super) fn player_era_at_least(&self, era: c6_rules::Era) -> Option<bool> {
        Some(self.player?.era >= era)
    }
    pub(super) fn age(&self, age: c6_rules::Age) -> Option<bool> {
        Some(self.player?.ages.age == age)
    }
    pub(super) fn has_capital(&self) -> Option<bool> {
        Some(self.player?.capital.is_some())
    }
    pub(super) fn has_tech(&self, tech: c6_core::TechKind) -> Option<bool> {
        Some(self.player?.has_tech(tech))
    }
    pub(super) fn has_civic(&self, civic: c6_core::CivicKind) -> Option<bool> {
        Some(self.player?.has_civic(civic))
    }
    pub(super) fn city_on_coast(&self) -> Option<bool> {
        Some(self.state.board().is_coastal_land(self.city?.plot))
    }
    pub(super) fn population_at_least(&self, n: u16) -> Option<bool> {
        Some(self.city?.population >= n)
    }
    pub(super) fn city_powered(&self) -> Option<bool> {
        Some(crate::economy::power::fully_powered(self.state, self.city?))
    }
    pub(super) fn city_loyalty(&self, min: i16, max: i16) -> Option<bool> {
        Some((min..=max).contains(&self.city?.loyalty))
    }
    pub(super) fn has_exact_building(&self, kind: c6_core::BuildingKind) -> Option<bool> {
        Some(self.city?.has_operating_building(kind))
    }
    pub(crate) fn has_building(&self, kind: c6_core::BuildingKind) -> bool {
        self.city.is_some_and(|c| {
            c.has_operating_building(self.state.mapped_building(self.owner(), kind))
        })
    }
    pub(super) fn ecstatic_city(&self) -> Option<bool> {
        Some(crate::economy::city_net_amenities(self.state, self.city?.id) >= 5)
    }
    pub(super) fn happy_city(&self) -> Option<bool> {
        Some(crate::economy::city_net_amenities(self.state, self.city?.id) >= 3)
    }
    pub(super) fn adjacency_at_least(&self, n: i32) -> bool {
        self.adjacency >= n
    }
    pub(super) fn is_capital(&self) -> Option<bool> {
        Some(self.player?.capital == self.city?.id)
    }
    pub(super) fn adjacent_terrain(&self, t: c6_rules::Terrain) -> Option<bool> {
        Some(self.state.adjacent_terrain(self.plot?, t))
    }
    pub(super) fn terrain(&self, t: c6_rules::Terrain) -> Option<bool> {
        Some(self.state.board().terrain(self.plot?) == t)
    }
    pub(super) fn feature(&self, f: c6_rules::Feature) -> Option<bool> {
        Some(self.state.board().feature(self.plot?) == f)
    }
    pub(super) fn hills(&self) -> Option<bool> {
        Some(self.state.board().is_hills(self.plot?))
    }
    pub(super) fn religious_unit(&self) -> bool {
        self.unit
            .is_some_and(|u| self.state.rules().unit(u.kind).religious_strength > 0)
    }
    pub(super) fn unit_type(&self, k: c6_core::UnitKind) -> bool {
        let kind = self.target.or_else(|| self.unit.map(|u| u.kind));
        kind == Some(k)
    }
    pub(super) fn builder(&self) -> Option<bool> {
        Some(self.unit_definition()?.flags.can_improve)
    }
    pub(super) fn settler(&self) -> Option<bool> {
        Some(self.unit_definition()?.flags.can_found_city)
    }
    pub(super) fn combat_unit(&self) -> Option<bool> {
        Some(self.unit_definition()?.is_combat())
    }
    pub(super) fn unit_domain(&self, domain: c6_rules::Domain) -> Option<bool> {
        Some(self.unit_definition()?.domain == domain)
    }
    pub(super) fn ability_tags(&self, tags: c6_rules::AbilityTags) -> Option<bool> {
        Some(self.unit_definition()?.flags.ability_tags.matches(tags))
    }
    pub(super) fn cavalry_ability_class(&self) -> Option<bool> {
        Some(self.unit_definition()?.cavalry_ability_class())
    }
    pub(super) fn unit_class(&self, class: c6_rules::UnitClass) -> Option<bool> {
        Some(self.unit_definition()?.class == class)
    }
    pub(super) fn promotion_class(&self, class: c6_rules::UnitClass) -> Option<bool> {
        Some(self.unit_definition()?.promotion_class == class)
    }
    pub(super) fn combat_attacking(&self) -> Option<bool> {
        Some(self.combat.as_ref()?.attacking)
    }
    pub(super) fn combat_defending(&self) -> Option<bool> {
        Some(!self.combat.as_ref()?.attacking)
    }
    pub(super) fn combat_method(&self, m: c6_rules::AttackMode) -> Option<bool> {
        Some(self.combat.as_ref()?.method == Some(m))
    }
    pub(super) fn combat_vs_anti_air(&self) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent?.flags.anti_air_class)
    }
    pub(super) fn combat_vs_unit_class(&self, cls: c6_rules::UnitClass) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent?.promotion_class == cls)
    }
    pub(super) fn major_handicap(
        &self,
        human: bool,
        min: c6_rules::Difficulty,
        max: c6_rules::Difficulty,
    ) -> bool {
        self.player.is_some_and(|p| {
            p.kind == PlayerKind::Major
                && p.human_difficulty.is_some() == human
                && p.difficulty()
                    .is_some_and(|d| (min as u8..=max as u8).contains(&(d as u8)))
        })
    }
    pub(super) fn city_state_of_category(&self, category: c6_rules::CityStateCategory) -> bool {
        self.player.is_some_and(|p| {
            p.kind == PlayerKind::CityState
                && p.city_state.is_some_and(|k| k.category() == category)
        })
    }
    pub(super) fn combat_units_at_least(&self, n: u8) -> bool {
        let state = self.state;

        self.player.is_some_and(|p| {
            let count = usize::from(n);
            p.units
                .iter()
                .filter_map(|&id| state.units().get(id))
                .filter(|u| u.hp > 0 && state.rules().unit(u.kind).is_combat())
                .take(count)
                .count()
                == count
        })
    }
    pub(super) fn at_peace_with_all_majors(&self) -> bool {
        let owner = self.owner();
        !self.state.players().iter().any(|(id, p)| {
            p.alive
                && p.kind == crate::state::PlayerKind::Major
                && id != owner
                && self.state.is_at_war(owner, id)
        })
    }
    pub(super) fn home_continent(&self) -> bool {
        let plot = self.plot;
        self.player
            .and_then(|p| p.home_continent)
            .zip(
                self.combat
                    .as_ref()
                    .map(|f| f.defender_plot)
                    .or(plot)
                    .or_else(|| self.city.map(|c| c.plot)),
            )
            .is_some_and(|(home, p)| self.state.board().continent(p) == home)
    }
    pub(super) fn different_religion(&self) -> Option<bool> {
        Some({
            let religion = |p: &crate::state::Player| {
                p.religion
                    .or_else(|| crate::progression::culture::majority_religion(self.state, p))
            };
            religion(self.foreign_player?)? != religion(self.player?)?
        })
    }
    pub(super) fn gp_class(&self, k: c6_rules::GreatPersonClass) -> bool {
        self.great_person == Some(k)
    }
    pub(super) fn military_advisory(&self, support: bool) -> bool {
        self.state.congress().resolutions.iter().any(|r| {
            r.support == support
                && matches!(r.target,crate::state::congress::Target::Units(class)
                if self.unit_definition().is_some_and(|def| def.promotion_class == class))
        })
    }
    pub(super) fn patronage(&self, support: bool) -> bool {
        let owner = self.owner();
        crate::diplomacy::congress::major_effects(self.state, owner).is_some_and(|c| {
            c.resolutions.iter().any(|r| {
                r.support == support
                    && matches!(r.target,crate::state::congress::Target::GreatPeople(class)
                if self.great_person == Some(class))
            })
        })
    }
    pub(super) fn military_alliance_production(&self) -> bool {
        let state = self.state;
        let owner = self.owner();
        self.target.is_some_and(|kind| {
            state.rules().unit(kind).formation != c6_rules::FormationClass::Civilian
                && state
                    .ally_at_level(owner, c6_rules::Alliance::Military, 2)
                    .is_some_and(|ally| {
                        state.players().iter().any(|(other, p)| {
                            p.alive
                                && p.kind == crate::state::PlayerKind::Major
                                && (state.is_at_war(owner, other) || state.is_at_war(ally, other))
                        })
                    })
        })
    }
    pub(super) fn shared_research(&self) -> bool {
        let owner = self.owner();
        self.state
            .ally_at_level(owner, c6_rules::Alliance::Research, 3)
            .and_then(|id| self.state.players().get(id))
            .zip(self.player)
            .is_some_and(|(ally, p)| {
                p.current_tech == ally.current_tech
                    || p.current_tech.is_some_and(|tech| ally.has_tech(tech))
                    || ally.current_tech.is_some_and(|tech| p.has_tech(tech))
            })
    }
    pub(super) fn common_military_enemy(&self) -> Option<bool> {
        let owner = self.owner();
        Some({
            let enemy = self.foreign_player?;
            matches!(enemy.kind, PlayerKind::Major | PlayerKind::CityState)
                && self.state.is_at_war(owner, enemy.id)
                && self.state.living_allies(owner).any(|(other, kind)| {
                    self.state.is_at_war(other, enemy.id)
                        && (kind == c6_rules::Alliance::Military
                            || [owner, other].into_iter().any(|id| {
                                self.state.players().get(id).and_then(|p| p.leader)
                                    == Some(c6_rules::Leader::Gilgamesh)
                            }))
                })
        })
    }
    pub(super) fn recent_city_capture(&self, duration: u32) -> Option<bool> {
        let recent = |turn, duration| crate::modifiers::recent(self.state.turn(), turn, duration);
        Some(recent(self.player?.city_captured_turn, duration))
    }
    pub(super) fn recent_liberation_war(&self) -> Option<bool> {
        let recent = |turn, duration| crate::modifiers::recent(self.state.turn(), turn, duration);
        Some(recent(self.player?.liberation_war_turn, 10))
    }
    pub(super) fn recent_territorial_war(&self) -> Option<bool> {
        let recent = |turn, duration| crate::modifiers::recent(self.state.turn(), turn, duration);
        Some(recent(self.player?.territorial_war_turn, 10))
    }
    pub(super) fn recent_surprise_war(&self) -> Option<bool> {
        let recent = |turn, duration| crate::modifiers::recent(self.state.turn(), turn, duration);
        Some(recent(self.player?.surprise_war_turn, 10))
    }
    pub(super) fn recent_war_received(&self) -> Option<bool> {
        let recent = |turn, duration| crate::modifiers::recent(self.state.turn(), turn, duration);
        Some(recent(self.player?.war_received_turn, 10))
    }
    pub(super) fn recent_city_liberation(&self) -> Option<bool> {
        let recent = |turn, duration| crate::modifiers::recent(self.state.turn(), turn, duration);
        Some(recent(self.player?.city_liberated_turn, 10))
    }
    pub(crate) fn golden_dedication(&self, d: c6_rules::Dedication) -> bool {
        self.player
            .is_some_and(|p| p.ages.age.is_golden() && p.ages.dedications.contains(d as usize))
    }
    pub(super) fn suzerain_of(&self, city: c6_rules::CityState) -> bool {
        let owner = self.owner();
        self.state.players().iter().any(|(id, p)| {
            p.alive
                && p.kind == crate::state::PlayerKind::CityState
                && p.city_state == Some(city)
                && self.state.suzerain(id) == Some(owner)
        })
    }
    pub(super) fn city_industry(&self, effect: Option<c6_rules::IndustryEffect>) -> bool {
        resources::industry(*self, effect, false)
    }
    pub(super) fn city_corporation(&self, effect: c6_rules::IndustryEffect) -> bool {
        resources::industry(*self, Some(effect), true)
    }
    pub(super) fn has_government_building_tier(&self, tier: u8) -> Option<bool> {
        Some(
            self.city?
                .buildings
                .iter_ones()
                .any(|i| self.state.rules().buildings[i].government_tier == tier),
        )
    }
    pub(super) fn city_product(&self, product: c6_rules::works::Product) -> Option<bool> {
        let owner = self.owner();
        Some({
            let c = self.city?;
            c.owner == owner
                && c.works
                    .iter()
                    .any(|w| matches!(w.kind, c6_rules::WorkKind::Product(k, _) if k == product))
        })
    }
    pub(super) fn owned_feature_within_three(&self, feature: c6_rules::Feature) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        Some({
            let c = self.city?;
            state
                .city_plots(c.id)
                .any(|p| b.owner(p) == Some(c.owner) && b.feature(p) == feature)
        })
    }
    pub(super) fn district_near_shallow_water(&self, kind: c6_core::DistrictKind) -> Option<bool> {
        let state = self.state;
        let operating = |c| completed_districts(state, c).filter(|d| !d.pillaged);
        let is_kind =
            |actual, kind| actual == kind || state.rules().district(actual).replaces == Some(kind);
        Some(operating(self.city?).any(|d| {
            is_kind(d.kind, kind) && state.adjacent_terrain(d.plot, c6_rules::Terrain::Coast)
        }))
    }
    pub(super) fn founder_worship_building(&self) -> Option<bool> {
        let state = self.state;

        Some({
            let c = self.city?;
            c.majority_religion()
                .and_then(|id| state.religions().get(id))
                .filter(|r| r.founder == c.owner)
                .and_then(|r| r.worship)
                .and_then(|id| state.rules().belief(id).worship_building)
                .is_some_and(|b| c.has_building(b))
        })
    }
    pub(super) fn has_worship_building(&self) -> Option<bool> {
        Some({
            let c = self.city?;
            c.buildings.iter_ones().any(|i| {
                self.state.rules().buildings[i].worship && !c.pillaged_buildings.contains(i)
            })
        })
    }
    pub(super) fn founded_by_another_player(&self) -> Option<bool> {
        Some({
            let c = self.city?;
            c.original_owner != c.owner
        })
    }
    pub(super) fn founded_coastal_home_continent(&self) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        Some({
            let c = self.city?;
            c.owner == c.original_owner
                && b.is_coastal_land(c.plot)
                && state.players().get(c.owner).is_some_and(|p| {
                    p.home_continent.or_else(|| {
                        state
                            .cities()
                            .get(p.original_capital)
                            .map(|home| b.continent(home.plot))
                    }) == Some(b.continent(c.plot))
                })
        })
    }
    pub(super) fn foreign_continent_city(&self) -> Option<bool> {
        let state = self.state;

        Some({
            let c = self.city?;
            state.players().get(c.owner).is_some_and(|p| {
                state.cities().get(p.capital).is_some()
                    && p.home_continent
                        .is_some_and(|home| home != state.board().continent(c.plot))
            })
        })
    }
    pub(super) fn specialty_districts(&self, n: u8) -> Option<bool> {
        let state = self.state;
        let operating = |c| completed_districts(state, c).filter(|d| !d.pillaged);
        Some({
            operating(self.city?)
                .filter(|d| state.rules().district(d.kind).specialty)
                .take(n as usize)
                .count()
                == n as usize
        })
    }
    pub(super) fn has_garrison(&self) -> Option<bool> {
        Some({
            let c = self.city?;
            self.state
                .players()
                .get(c.owner)?
                .retained_garrisons
                .contains(&c.id)
                || crate::economy::center_arrival(self.state, c).is_some()
                || crate::economy::garrisons(self.state, c).next().is_some()
        })
    }
    pub(super) fn no_specialty_district(&self) -> Option<bool> {
        let state = self.state;

        Some(
            !completed_districts(state, self.city?)
                .any(|d| state.rules().district(d.kind).specialty),
        )
    }
    pub(super) fn river_holy_site(&self) -> Option<bool> {
        let state = self.state;
        let operating = |c| completed_districts(state, c).filter(|d| !d.pillaged);
        Some(operating(self.city?).any(|d| {
            state.rules().district(d.kind).role == c6_rules::DistrictRole::HolySite
                && state.board().has_any_river(d.plot)
        }))
    }
    pub(crate) fn has_district(&self, kind: c6_core::DistrictKind) -> bool {
        (|| {
            let state = self.state;

            let operating = |c| completed_districts(state, c).filter(|d| !d.pillaged);
            let is_kind = |actual, kind| {
                actual == kind || state.rules().district(actual).replaces == Some(kind)
            };
            Some(operating(self.city?).any(|d| is_kind(d.kind, kind)))
        })()
        .unwrap_or(false)
    }
    pub(super) fn has_world_wonder(&self) -> Option<bool> {
        let state = self.state;

        Some({
            let id = self.city?.id;
            state
                .rules()
                .wonders
                .iter()
                .any(|d| state.wonder_city(d.kind) == Some(id))
        })
    }
    pub(super) fn has_national_park(&self) -> Option<bool> {
        Some(crate::progression::parks::has_tourism(
            self.state,
            self.city?.id,
        ))
    }
    pub(super) fn festival_luxury(&self) -> Option<bool> {
        let state = self.state;
        let rules = state.rules();
        let b = state.board();
        let plot = self.plot;
        let neighbors = |plot| {
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        let active_district = |p| {
            b.district(p)
                .and_then(|id| state.districts().get(id))
                .filter(|d| d.completed && !d.pillaged)
        };
        let adjacent_district = |p, kind| {
            b.retained_adjacency
                .iter()
                .find(|&&(q, k, _)| q == p && k == kind)
                .map(|x| x.2)
                .unwrap_or_else(|| {
                    neighbors(p)
                        .filter_map(active_district)
                        .any(|d| d.kind == kind || rules.district(d.kind).replaces == Some(kind))
                })
        };
        Some({
            let p = plot?;
            let res = rules.resource(b.resource(p)?);
            let theater = c6_core::DistrictKind::TheaterSquare;
            res.class == c6_rules::ResourceClass::Luxury
                && state.sees_resource(self.player?, res)
                && !b.is_improvement_pillaged(p)
                && b.improvement(p) == Some(res.improvement_on(b.terrain(p)))
                && (adjacent_district(p, theater)
                    || neighbors(p).any(|n| {
                        b.improvement(n) == Some(c6_core::ImprovementKind::Chateau)
                            && !b.is_improvement_pillaged(n)
                    }))
        })
    }
    pub(super) fn adjacent_improvement(&self, kind: c6_core::ImprovementKind) -> Option<bool> {
        let b = self.state.board();
        Some(
            b.geometry()
                .neighbors_raw(self.city?.plot)
                .into_iter()
                .filter_map(c6_core::PlotId::into_option)
                .any(|p| b.improvement(p) == Some(kind) && !b.is_improvement_pillaged(p)),
        )
    }
    pub(super) fn divine_wind(&self) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        Some({
            let p = self.combat.as_ref()?.defender_plot;
            let tags = self.unit_definition()?.flags.ability_tags;
            tags.matches(c6_rules::AbilityTags::LAND_TRAINING.or(c6_rules::AbilityTags::ADMIRAL))
                && (b.is_coastal_land(p) || b.terrain(p) == c6_rules::Terrain::Coast)
        })
    }
    pub(super) fn established_titles(&self, n: u8) -> Option<bool> {
        Some({
            let g = self.player?.governor_at(self.city?.id)?;
            self.player?.is_established(g) && self.player?.governor_title_count(g) >= n
        })
    }
    pub(super) fn has_governor(&self) -> Option<bool> {
        Some(crate::diplomacy::loyalty::city_has_governor(
            self.state,
            self.city?.id,
        ))
    }
    pub(super) fn producing_district_type(&self, expected: c6_core::DistrictKind) -> Option<bool> {
        Some(matches!(self.production_item()?, Item::District {kind,..} if kind==expected))
    }
    pub(super) fn producing_district(&self, role: c6_rules::DistrictRole) -> Option<bool> {
        Some({
            matches!(self.production_item()?, Item::District {kind,..} if self.state.rules().district(kind).role == role)
        })
    }
    pub(super) fn producing_near_river(&self) -> Option<bool> {
        let b = self.state.board();
        Some(match self.production_item()? {
            Item::District { plot, .. } => plot.is_some() && b.has_any_river(plot),
            Item::Wonder { kind, plot } => {
                plot.is_some() && !b.wonder_pillaged(kind) && b.has_any_river(plot)
            }
            _ => false,
        })
    }
    pub(super) fn wonder_era_between(
        &self,
        first: c6_rules::Era,
        last: c6_rules::Era,
    ) -> Option<bool> {
        Some({
            matches!(self.production_item()?,Item::Wonder {kind,..} if (first..=last).contains(&self.state.rules().wonder(kind).era))
        })
    }
    pub(super) fn wonder_era_at_most(&self, era: c6_rules::Era) -> Option<bool> {
        Some(
            matches!(self.production_item()?,Item::Wonder {kind,..} if self.state.rules().wonder(kind).era <= era),
        )
    }
    pub(super) fn producing_building(&self, kind: c6_core::BuildingKind) -> Option<bool> {
        let owner = self.owner();
        Some(self.production_item()? == Item::Building(self.state.mapped_building(owner, kind)))
    }
    pub(super) fn producing_building_in(&self, role: c6_rules::DistrictRole) -> Option<bool> {
        let rules = self.state.rules();
        Some({
            matches!(self.production_item()?, Item::Building(k) if rules.district(rules.building(k).district).role == role)
        })
    }
    pub(super) fn producing_weapon_project(&self) -> Option<bool> {
        Some(
            matches!(self.production_item()?, Item::Project(k) if self.state.rules().project(k).weapon.is_some()),
        )
    }
    pub(super) fn producing_flood_barrier(&self) -> Option<bool> {
        Some({
            matches!(self.production_item()?, Item::Building(k) if self.state.rules().building(k).blocks_coastal_flooding)
        })
    }
    pub(super) fn producing_walls(&self) -> Option<bool> {
        Some({
            matches!(self.production_item()?, Item::Building(k) if self.state.rules().building(k).outer_defense_hp > 0)
        })
    }
    pub(super) fn district_role(&self, role: c6_rules::DistrictRole) -> bool {
        let state = self.state;
        let plot = self.plot;
        plot.is_some_and(|plot| {
            let kind = match self.production {
                Some(crate::state::ProductionItem::District { kind, plot: site })
                    if site == plot =>
                {
                    Some(kind)
                }
                _ => state
                    .board()
                    .district(plot)
                    .and_then(|id| state.districts().get(id))
                    .map(|d| d.kind),
            };
            kind.is_some_and(|k| state.rules().district(k).role == role)
        })
    }
    pub(super) fn on_or_adjacent_to_coast(&self) -> bool {
        let plot = self.plot;
        plot.or_else(|| self.city.map(|c| c.plot))
            .is_some_and(|p| on_or_adjacent_to_coast(self.state, p))
    }
    pub(super) fn visible_resource(&self) -> Option<bool> {
        Some(
            crate::visibility::live_resource_report(self.state, self.player?, self.plot?).is_some(),
        )
    }
    pub(super) fn nearby_friendly_unit(&self, k: c6_core::UnitKind) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();
        Some({
            // The Hoplite checks adjacency before attaching its strength bonus.
            let center = self.combat.as_ref()?.defender_plot;
            state
                .board()
                .geometry()
                .neighborhood(center, 1)
                .flat_map(|p| state.units_at(p))
                .filter_map(|id| state.units().get(id))
                .any(|u| {
                    let applies = u.kind == k;
                    applies
                        && self.observer.is_none_or(|p| {
                            p.id == u.owner || crate::visibility::sees_unit(state, p, u)
                        })
                        && (u.owner == owner
                            || state.same_team(owner, u.owner)
                            || state.living_allies(owner).any(|(ally, _)| ally == u.owner)
                            || state.suzerain(u.owner) == Some(owner))
                })
        })
    }
    pub(super) fn adjacent_friendly_hoplite(&self) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();

        Some({
            // The Hoplite checks adjacency before attaching its strength bonus.
            let center = self.plot?;
            state
                .board()
                .geometry()
                .neighborhood(center, 1)
                .skip(1)
                .flat_map(|p| state.units_at(p))
                .filter_map(|id| state.units().get(id))
                .any(|u| {
                    let applies = {
                        u.kind == c6_core::UnitKind::GreekHoplite
                            && self.unit.is_none_or(|subject| subject.id != u.id)
                    };
                    applies
                        && self.observer.is_none_or(|p| {
                            p.id == u.owner || crate::visibility::sees_unit(state, p, u)
                        })
                        && (u.owner == owner
                            || state.same_team(owner, u.owner)
                            || state.living_allies(owner).any(|(ally, _)| ally == u.owner)
                            || state.suzerain(u.owner) == Some(owner))
                })
        })
    }
    pub(super) fn near_friendly_religious_unit(&self) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();

        Some({
            // The Hoplite checks adjacency before attaching its strength bonus.
            let center = self.plot?;
            state
                .board()
                .geometry()
                .neighborhood(center, 1)
                .flat_map(|p| state.units_at(p))
                .filter_map(|id| state.units().get(id))
                .any(|u| {
                    let applies = state
                        .rules()
                        .unit(u.kind)
                        .flags
                        .ability_tags
                        .matches(c6_rules::AbilityTags::RELIGIOUS_ALL);
                    applies
                        && self.observer.is_none_or(|p| {
                            p.id == u.owner || crate::visibility::sees_unit(state, p, u)
                        })
                        && (u.owner == owner
                            || state.same_team(owner, u.owner)
                            || state.living_allies(owner).any(|(ally, _)| ally == u.owner)
                            || state.suzerain(u.owner) == Some(owner))
                })
        })
    }
    pub(super) fn combat_near_friendly_territory(&self, radius: u16) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();
        Some({
            use crate::movement::borders::{Territory, territory_of};
            state
                .board()
                .geometry()
                .neighborhood(self.combat.as_ref()?.defender_plot, radius)
                .any(|p| territory_of(state, owner, self.owner_at(p)) == Territory::Friendly)
        })
    }
    pub(super) fn combat_on_ocean(&self) -> Option<bool> {
        Some({
            let p = self.combat.as_ref()?.defender_plot;
            self.observer.map_or_else(
                || self.state.board().terrain(p),
                |o| o.remembered[p.index()].terrain,
            ) == c6_rules::Terrain::Ocean
        })
    }
    pub(super) fn near_park(&self, owned: bool) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();

        Some({
            let center = self.plot?;
            state.parks().iter().any(|park| {
                (!owned
                    || state
                        .cities()
                        .get(park.city)
                        .is_some_and(|c| c.owner == owner))
                    && park
                        .plots
                        .iter()
                        .any(|&p| state.board().geometry().distance(center, p) <= 2)
            })
        })
    }
    pub(super) fn adjacent_feature(&self, f: c6_rules::Feature) -> Option<bool> {
        let b = self.state.board();
        let plot = self.plot;
        let neighbors = |plot| {
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        Some(neighbors(plot?).any(|p| b.feature(p) == f))
    }
    pub(super) fn adjacent_natural_wonder(&self) -> Option<bool> {
        let b = self.state.board();
        let plot = self.plot;
        let neighbors = |plot| {
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        Some(neighbors(plot?).any(|p| b.natural_wonder(p).is_some()))
    }
    pub(super) fn adjacent_owned_wonder(&self) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        let plot = self.plot;
        let neighbors = |plot| {
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        Some({
            let plot = plot?;
            neighbors(plot)
                .any(|p| b.owner(plot) == b.owner(p) && state.completed_wonder_at(p).is_some())
        })
    }
    pub(super) fn appeal_at_least(&self, n: i32) -> Option<bool> {
        Some(crate::progression::parks::appeal(self.state, self.plot?) >= n)
    }
    pub(super) fn adjacent_district(&self, kind: c6_core::DistrictKind) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        let plot = self.plot;
        let neighbors = |plot| {
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        let active_district = |p| {
            b.district(p)
                .and_then(|id| state.districts().get(id))
                .filter(|d| d.completed && !d.pillaged)
        };
        let adjacent_district = |p, kind| {
            b.retained_adjacency
                .iter()
                .find(|&&(q, k, _)| q == p && k == kind)
                .map(|x| x.2)
                .unwrap_or_else(|| {
                    neighbors(p).filter_map(active_district).any(|d| {
                        d.kind == kind || state.rules().district(d.kind).replaces == Some(kind)
                    })
                })
        };
        Some(adjacent_district(plot?, kind))
    }
    pub(super) fn near_holy_site(&self, radius: u32) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        let active_district = |p| {
            b.district(p)
                .and_then(|id| state.districts().get(id))
                .filter(|d| d.completed && !d.pillaged)
        };
        Some(
            b.geometry()
                .in_radius(self.plot?, radius)
                .filter_map(|(p, _)| active_district(p))
                .any(|d| state.rules().district(d.kind).role == c6_rules::DistrictRole::HolySite),
        )
    }
    pub(super) fn on_river(&self) -> Option<bool> {
        Some(self.state.board().has_any_river(self.plot?))
    }
    pub(super) fn replacing_improvement(&self, kind: c6_core::ImprovementKind) -> Option<bool> {
        Some(self.state.board().improvement(self.plot?) == Some(kind))
    }
    pub(super) fn improvement(&self, kind: c6_core::ImprovementKind) -> Option<bool> {
        let b = self.state.board();
        let plot = self.plot;
        Some({
            let plot = plot?;
            b.improvement(plot) == Some(kind) && !b.is_improvement_pillaged(plot)
        })
    }
    pub(super) fn fresh_water(&self) -> Option<bool> {
        Some(self.state.board().has_fresh_water(self.plot?))
    }
    pub(super) fn plot_resource(&self, kind: c6_core::ResourceKind) -> Option<bool> {
        Some(self.state.board().resource(self.plot?) == Some(kind))
    }
    pub(super) fn improved_resource(&self, class: c6_rules::ResourceClass) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        let plot = self.plot;
        Some({
            let plot = plot?;
            b.improvement(plot).is_some()
                && !b.is_improvement_pillaged(plot)
                && b.resource(plot).is_some_and(|id| {
                    let res = state.rules().resource(id);
                    res.class == class
                        && ((res.reveal_tech.is_none() && res.reveal_civic.is_none())
                            || self.player.is_some_and(|p| state.sees_resource(p, res)))
                })
        })
    }
    pub(super) fn old_growth_woods(&self) -> Option<bool> {
        let state = self.state;
        let b = state.board();
        let plot = self.plot;
        Some({
            let plot = plot?;
            b.feature(plot) == c6_rules::Feature::Woods
                && !b.has_feature_been_added(plot)
                && self.player.is_some_and(|player| {
                    crate::economy::actions::can_plant_woods(state.rules(), player)
                })
        })
    }
    pub(super) fn passable_feature(&self) -> Option<bool> {
        let b = self.state.board();
        let plot = self.plot;
        Some({
            let plot = plot?;
            b.has_feature(plot) && (b.is_passable_land(plot) || b.is_navigable_water(plot))
        })
    }
    pub(super) fn has_not_improved(&self) -> Option<bool> {
        Some(self.state.board().improvement(self.plot?).is_none())
    }
    pub(super) fn unit_flanked(&self) -> Option<bool> {
        let state = self.state;
        let rules = state.rules();
        let plot = self.plot;
        let neighbors = |plot| {
            state
                .board()
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        Some({
            let p = plot?;
            state
                .units_at(p)
                .filter_map(|id| state.units().get(id))
                .filter(|u| rules.unit(u.kind).on_primary_layer())
                .any(|occupant| {
                    neighbors(p)
                        .flat_map(|n| state.units_at(n))
                        .filter_map(|id| state.units().get(id))
                        .filter(|u| {
                            let d = rules.unit(u.kind);
                            u.owner != occupant.owner
                                && u.hp > 0
                                && d.on_primary_layer()
                                && d.is_combat()
                        })
                        .nth(1)
                        .is_some()
                })
        })
    }
    pub(super) fn in_wonder_city(&self, k: c6_core::WonderKind) -> bool {
        let plot = self.plot;
        self.state.wonder_city(k).is_some_and(|city| {
            self.city
                .map(|c| c.id)
                .or_else(|| plot.and_then(|p| self.state.board().city_owner(p)))
                == Some(city)
        })
    }
    pub(super) fn near_wonder(&self, k: c6_core::WonderKind, range: u32) -> bool {
        let city = self.city;
        self.state
            .wonder_city(k)
            .and_then(|city| self.state.cities().get(city))
            .zip(city)
            .is_some_and(|(host, c)| {
                host.territory.iter().any(|&p| {
                    self.state.board().wonder(p) == Some(k)
                        && self.state.board().geometry().distance(p, c.plot) <= range
                })
            })
    }
    pub(super) fn near_coast(&self) -> bool {
        let plot = self.plot;
        self.combat
            .as_ref()
            .as_ref()
            .map(|f| f.defender_plot)
            .or(plot)
            .is_some_and(|p| {
                self.state.board().is_coastal_land(p)
                    || self.state.board().terrain(p) == c6_rules::Terrain::Coast
            })
    }
    pub(super) fn friendly_territory(&self) -> bool {
        let owner = self.owner();
        let plot = self.plot;
        self.movement
            .map(MovementSite::friendly)
            .or_else(|| self.ground.map(|(_, owned)| owned))
            .or(self.friendly)
            .unwrap_or_else(|| plot.is_some_and(|p| self.state.board().owner(p) == Some(owner)))
    }
    pub(super) fn enemy_territory(&self) -> bool {
        let state = self.state;
        let owner = self.owner();
        let plot = self.plot;
        let at_war = || {
            plot.and_then(|p| state.board().owner(p))
                .is_some_and(|id| state.is_at_war(owner, id))
        };
        self.movement.map_or_else(at_war, MovementSite::enemy)
    }
    pub(super) fn at_war_with_plot_owner(&self) -> bool {
        let state = self.state;
        let owner = self.owner();
        let plot = self.plot;
        let at_war = || {
            plot.and_then(|p| state.board().owner(p))
                .is_some_and(|id| state.is_at_war(owner, id))
        };
        self.movement.map_or_else(at_war, MovementSite::at_war)
    }
    pub(super) fn follows_founded_religion(&self) -> Option<bool> {
        let owner = self.owner();
        Some({
            let c = self.religious_target()?;
            (c.owner == owner)
                && Some(c.majority_religion()?)
                    == crate::progression::religion::benefits::founder_faith(
                        self.state,
                        self.player?,
                    )
        })
    }
    pub(super) fn foreign_city_following_religion(&self) -> Option<bool> {
        let owner = self.owner();
        Some({
            let c = self.religious_target()?;
            c.owner != owner
                && Some(c.majority_religion()?)
                    == crate::progression::religion::benefits::founder_faith(
                        self.state,
                        self.player?,
                    )
        })
    }
    pub(super) fn industry_unit(&self, effect: c6_rules::IndustryEffect) -> bool {
        self.target.is_some_and(|kind| {
            self.state
                .rules()
                .industry
                .as_ref()
                .is_some_and(|mode| mode.unit_effects[kind.index()] == Some(effect))
        })
    }
    pub(super) fn in_escort(&self) -> bool {
        self.unit.is_some_and(|u| {
            u.escort.is_some() && !self.combat.as_ref().is_some_and(|c| c.detached)
        })
    }
    pub(super) fn guided_religious_unit(&self) -> bool {
        let plot = self.plot;
        self.unit.is_some_and(|u| {
            crate::progression::religion::guru::guided_in(
                self.state,
                u,
                plot.unwrap_or(u.plot),
                self.observer.map(|p| p.id),
            )
        })
    }
    pub(super) fn religious_shore_grant(&self) -> bool {
        self.unit
            .is_some_and(|u| self.state.unit_grants(u.id).religious_shores)
    }
    pub(super) fn levied(&self) -> bool {
        self.unit
            .map(|c| c.id)
            .is_some_and(|id| self.state.diplomacy().is_levied(id))
    }
    pub(super) fn unit_era_at_most(&self, era: c6_rules::Era) -> Option<bool> {
        let owner = self.owner();
        Some(crate::combat::unit_era(self.state, owner, self.unit_definition()?) <= era)
    }
    pub(super) fn unit_on_vegetation(&self, owned: bool) -> bool {
        movement::unit_ground(self.state, self) == Some((true, owned))
    }
    pub(super) fn formation(&self, rank: c6_rules::MilitaryFormation) -> bool {
        self.unit.map(|u| u.formation) == Some(rank)
    }
    pub(super) fn military_unit(&self) -> bool {
        self.target.is_some_and(|k| {
            self.state.rules().unit(k).formation != c6_rules::FormationClass::Civilian
        })
    }
    pub(super) fn embarked(&self) -> bool {
        self.unit.is_some_and(|u| u.embarked)
    }
    pub(super) fn training_class(
        &self,
        class: c6_rules::UnitClass,
        first: c6_rules::Era,
        last: c6_rules::Era,
    ) -> bool {
        let state = self.state;

        self.target.is_some_and(|kind| {
            let d = state.rules().unit(kind);
            d.promotion_class == class
                && (first..=last).contains(&d.training_era(state.start_era()))
        })
    }
    pub(super) fn opponent_free_cities(&self) -> Option<bool> {
        Some(self.foreign_player?.kind == crate::state::PlayerKind::FreeCities)
    }
    pub(super) fn opponent_age(&self, age: c6_rules::Age) -> Option<bool> {
        Some(self.foreign_player?.ages.age == age)
    }
    pub(super) fn opponent_minor(&self) -> Option<bool> {
        Some(self.foreign_player?.kind == PlayerKind::CityState)
    }
    pub(super) fn opponent_era_at_least(&self, era: c6_rules::Era) -> Option<bool> {
        let rules = self.state.rules();
        Some({
            let d = self.combat.as_ref()?.opponent?;
            d.prereq_tech
                .map(|t| rules.tech(t).era)
                .max(d.prereq_civic.map(|c| rules.civic(c).era))
                .is_some_and(|e| e >= era)
        })
    }
    pub(super) fn combat_outside_own_territory(&self) -> Option<bool> {
        let owner = self.owner();
        Some(self.owner_at(self.combat.as_ref()?.defender_plot) != Some(owner))
    }
    pub(super) fn combat_in_friendly_territory(&self) -> Option<bool> {
        let owner = self.owner();
        Some({
            use crate::movement::borders::{Territory, territory_of};
            let territory = self.owner_at(self.combat.as_ref()?.defender_plot);
            territory_of(self.state, owner, territory) == Territory::Friendly
        })
    }
    pub(super) fn combat_in_or_unit_adjacent_to_owned(&self) -> Option<bool> {
        let owner = self.owner();
        let plot = self.plot;
        let neighbors = |plot| {
            self.state
                .board()
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        Some({
            self.owner_at(self.combat.as_ref()?.defender_plot) == Some(owner)
                || (self.owner_at(plot?) != Some(owner)
                    && neighbors(plot?).any(|p| self.owner_at(p) == Some(owner)))
        })
    }
    pub(super) fn combat_vs_stronger_unit(&self) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent?.melee > self.unit_definition()?.melee)
    }
    pub(super) fn combat_vs_city_or_district(&self) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent_is_site)
    }
    pub(super) fn combat_vs_domain(&self, d: c6_rules::Domain) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent?.domain == d)
    }
    pub(super) fn combat_vs_fortified(&self) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent_fortified)
    }
    pub(super) fn combat_vs_wounded(&self) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent_is_wounded)
    }
    pub(super) fn combat_on_hills(&self) -> Option<bool> {
        Some(movement::combat_ground(self, *self.combat.as_ref()?).0)
    }
    pub(super) fn combat_in_woods(&self) -> Option<bool> {
        Some(movement::combat_ground(self, *self.combat.as_ref()?).1 == c6_rules::Feature::Woods)
    }
    pub(super) fn combat_on_rough_terrain(&self) -> Option<bool> {
        Some({
            let (hills, feature) = movement::combat_ground(self, *self.combat.as_ref()?);
            hills || feature.vegetation()
        })
    }
    pub(super) fn attacker_on_defensive_improvement(&self) -> Option<bool> {
        let state = self.state;

        Some({
            let b = state.board();
            !b.is_improvement_pillaged(self.combat.as_ref()?.attacker_plot)
                && b.improvement(self.combat.as_ref()?.attacker_plot)
                    .is_some_and(|k| state.rules().improvement(k).defense_bonus >= 1)
        })
    }
    pub(super) fn combat_vs_barbarian(&self) -> Option<bool> {
        Some(self.combat.as_ref()?.opponent_is_barbarian)
    }
    pub(super) fn combat_on_district_or_city(&self) -> Option<bool> {
        Some(self.combat_district(self.plot?, false))
    }
    pub(super) fn defender_on_district(&self) -> Option<bool> {
        Some(self.combat_district(self.combat.as_ref()?.defender_plot, false))
    }
    pub(super) fn defender_on_defensible_district(&self) -> Option<bool> {
        Some(self.combat_district(self.combat.as_ref()?.defender_plot, true))
    }
    pub(super) fn international_route(&self) -> bool {
        let owner = self.owner();
        let plot = self.plot;
        let partner = || {
            plot.map_or(self.foreign_player.map(|p| p.id), |p| {
                self.state.board().owner(p)
            })
        };
        let foreign = || partner().filter(|&p| p != owner);
        foreign().is_some()
    }
    pub(super) fn allied_route(&self) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();
        let plot = self.plot;
        let partner = || {
            plot.map_or(self.foreign_player.map(|p| p.id), |p| {
                state.board().owner(p)
            })
        };
        let foreign = || partner().filter(|&p| p != owner);
        Some(state.diplomacy().get(owner, foreign()?).alliance)
    }
    pub(super) fn suzerain_route(&self) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();
        let plot = self.plot;
        let partner = || {
            plot.map_or(self.foreign_player.map(|p| p.id), |p| {
                state.board().owner(p)
            })
        };
        let foreign = || partner().filter(|&p| p != owner);
        Some({
            let partner = foreign()?;
            state.suzerain(partner) == Some(owner) || state.suzerain(owner) == Some(partner)
        })
    }
    pub(super) fn city_state_route(&self) -> Option<bool> {
        let state = self.state;
        let owner = self.owner();
        let plot = self.plot;
        let partner = || {
            plot.map_or(self.foreign_player.map(|p| p.id), |p| {
                state.board().owner(p)
            })
        };
        let foreign = || partner().filter(|&p| p != owner);
        Some(state.players().get(foreign()?)?.kind == PlayerKind::CityState)
    }
    pub(super) fn dominant_over_plot_owner(&self) -> Option<bool> {
        let owner = self.owner();
        let plot = self.plot;
        let partner = || {
            plot.map_or(self.foreign_player.map(|p| p.id), |p| {
                self.state.board().owner(p)
            })
        };
        let foreign = || partner().filter(|&p| p != owner);
        Some(
            self.player?
                .tourism
                .dominant_over
                .contains(foreign()?.index()),
        )
    }
    pub(super) fn trading_post_in_target(&self) -> bool {
        let owner = self.owner();
        self.foreign_player.is_some_and(|p| {
            p.cities.iter().any(|&id| {
                self.state
                    .cities()
                    .get(id)
                    .is_some_and(|c| c.trading_posts.contains(owner.index()))
            })
        })
    }
    pub(super) fn city_capital_distance(&self, min: u32, max: u32) -> bool {
        self.city.is_some_and(|city| {
            self.state
                .players()
                .get(city.owner)
                .and_then(|p| self.state.cities().get(p.capital))
                .is_some_and(|c| {
                    (min..=max).contains(&self.state.board().geometry().distance(city.plot, c.plot))
                })
        })
    }
    pub(super) fn city_terrain_count(&self, t: c6_rules::Terrain, amount: u8) -> bool {
        self.city.is_some_and(|c| {
            // XP2 starts the count at one, then visits the center and three
            // rings. Other cities' tiles qualify when they have the same owner.
            let b = self.state.board();
            let needed = usize::from(amount.saturating_sub(1));
            b.geometry()
                .neighborhood(c.plot, 3)
                .filter(|&p| b.owner(p) == Some(c.owner) && b.terrain(p) == t)
                .take(needed)
                .count()
                == needed
        })
    }
    pub(super) fn unit_near_capital(&self, range: u32) -> bool {
        self.unit.is_some_and(|u| {
            self.state
                .players()
                .get(u.owner)
                .and_then(|p| self.state.cities().get(p.capital))
                .is_some_and(|c| self.state.board().geometry().distance(u.plot, c.plot) <= range)
        })
    }
    pub(super) fn receives_city_state_bonus(&self, kind: c6_rules::CityState) -> bool {
        let owner = self.owner();
        let plot = self.plot;
        match kind {
            c6_rules::CityState::Vilnius => self.state.players().iter().any(|(id, minor)| {
                minor.alive
                    && minor.city_state == Some(c6_rules::CityState::Vilnius)
                    && self.state.suzerain(id).is_some_and(|patron| {
                        patron == owner
                            || self
                                .state
                                .ally_at_level(owner, c6_rules::Alliance::Economic, 3)
                                == Some(patron)
                    })
            }),
            c6_rules::CityState::Auckland
                if plot
                    .is_some_and(|p| self.state.board().inland_auckland.contains(&(owner, p))) =>
            {
                false
            }
            c6_rules::CityState::NanMadol
                if plot
                    .is_some_and(|p| self.state.board().inland_districts.contains(&(owner, p))) =>
            {
                false
            }
            _ => self.state.has_city_state_bonus(owner, kind),
        }
    }
    pub(super) fn established_governor(&self, g: c6_rules::GovernorKind) -> Option<bool> {
        Some(match g {
            c6_rules::GovernorKind::Ibrahim => {
                let site = self.city?.id;
                self.state
                    .players()
                    .iter()
                    .any(|(_, p)| p.governor_assignments[g as usize] == site && p.is_established(g))
            }
            _ => {
                self.player?.governor_assignments[g as usize] == self.city?.id
                    && self.player?.is_established(g)
            }
        })
    }
    pub(super) fn established_promotion(&self, title: c6_rules::GovernorPromotion) -> Option<bool> {
        Some(match title {
            c6_rules::GovernorPromotion::LocalInformants => {
                let id = self.city?.id;
                self.state
                    .players()
                    .iter()
                    .any(|(_, p)| p.alive && p.has_established_promotion(id, title))
            }
            _ => self.player?.has_established_promotion(self.city?.id, title),
        })
    }
    pub(super) fn retired(&self, k: c6_rules::great_people::actions::Legacy) -> Option<bool> {
        let owner = self.owner();
        Some(if k.applies_to_city() {
            self.city
                .is_some_and(|c| c.owner == owner && c.city_legacies.contains(k as usize))
        } else {
            self.player?.gp_bonuses.contains(k as usize)
        })
    }
}
impl Evaluation<'_> {
    fn owner_at(&self, plot: PlotId) -> Option<PlayerId> {
        if let Some(observer) = self.observer {
            observer
                .discovered
                .contains(plot.index())
                .then(|| observer.remembered[plot.index()].owner())
                .flatten()
        } else {
            self.state.board().owner(plot)
        }
    }
}
fn completed_districts<'a>(
    state: &'a GameState,
    city: &'a crate::state::City,
) -> impl Iterator<Item = &'a crate::state::District> {
    city.districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| d.completed)
}
impl Evaluation<'_> {
    // Religious combat checks the proposed position, including a projected defender.
    fn religious_target(&self) -> Option<&crate::state::City> {
        let plot = self.plot?;
        let def = self.state.rules().unit(self.unit?.kind);
        if def.formation == c6_rules::FormationClass::Support
            || (def.religious_strength != 0 && !def.flags.requires_inquisition)
        {
            return None;
        }
        if let Some(viewer) = self.observer
            && !viewer.visible.contains(plot.index())
        {
            return None;
        }
        let unit = self.unit?;
        let city = if plot == unit.plot {
            self.state.religious_site(unit)?
        } else {
            self.state.board().city_owner(plot)?
        };
        self.state.cities().get(city)
    }
    fn production_item(&self) -> Option<crate::state::ProductionItem> {
        use crate::state::ProductionItem as Item;
        self.production
            .or_else(|| self.city.and_then(|c| c.active_order()).map(|o| o.item))
            .and_then(|order| match order {
                // Repairs use the same building and zoning multipliers.
                Item::RepairDistrict(id) => {
                    self.state.districts().get(id).map(|d| Item::District {
                        kind: d.kind,
                        plot: d.plot,
                    })
                }
                Item::RepairBuilding(kind) => Some(Item::Building(kind)),
                item => Some(item),
            })
    }
    fn combat_district(&self, plot: PlotId, defensible: bool) -> bool {
        let (rules, state) = (self.state.rules(), self.state);
        // IsDefensible always accepts the city center. The separate
        // PlotHasAnyDistrict and PlotUnitCityHasAnyDistrict requirements
        // default MustBeFunctioning to true, even at a city center.
        let matches_district = |kind, active: bool, garrison: bool| {
            let def = rules.district(kind);
            if defensible {
                def.role == c6_rules::DistrictRole::Center || active && def.defensible && garrison
            } else {
                active
            }
        };
        if let Some(observer) = self.observer
            && !observer.visible.contains(plot.index())
        {
            let m = observer.remembered[plot.index()];
            return m.district_kind.is_some()
                && matches_district(
                    m.district_kind,
                    m.navigation & crate::state::RememberedPlot::DISTRICT_ACTIVE != 0,
                    m.navigation & crate::state::RememberedPlot::NO_GARRISON == 0,
                );
        }
        state
            .board()
            .district(plot)
            .and_then(|id| state.districts().get(id))
            .is_some_and(|d| matches_district(d.kind, d.completed && !d.pillaged, d.max_hp > 0))
    }
}
