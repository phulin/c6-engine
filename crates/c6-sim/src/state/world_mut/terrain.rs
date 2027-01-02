//! Changes to terrain, features and resources.
use super::WorldMut;
use crate::visibility::units::geometry::{Edit, preserve};
use c6_core::{EntityId, NaturalWonderKind, PlotId, ResourceKind};
use c6_rules::modifier::CityChange;
use c6_rules::{Feature, Terrain};

impl WorldMut<'_> {
    pub fn set_terrain(&mut self, plot: PlotId, terrain: Terrain, hills: bool) {
        let i = plot.index();
        let old = self.state.board.terrain[i];
        let changed = old != terrain || self.board().is_hills(plot) != hills;
        if changed && self.state.cities.slot_count() > 0 {
            self.state.board.initialize_appeal(plot, 1);
        }
        if old != terrain {
            self.state.board.terrain[i] = terrain;
            self.state.terrain_changed(plot);
            if let Some((_, city)) = self.state.city_at_plot(plot) {
                self.update_open_air_museums(city.owner, None, None);
            }
            if old == Terrain::Snow || terrain == Terrain::Snow {
                self.snow_output(plot);
            }
        }
        if old.is_passable_land() != terrain.is_passable_land() {
            self.state.board.refresh_fresh_water(plot);
        }
        if hills {
            self.state.board.hills.insert(i);
        } else {
            self.state.board.hills.remove(i);
        }
        if changed {
            preserve(self, Edit::Terrain(plot));
        }
        if old.is_water() != terrain.is_water() {
            for center in self
                .state
                .board
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if let Some((id, _)) = self.state.city_at_plot(center) {
                    // Editing the base coastline changes the founding site.
                    // Sea-level rise leaves existing city domains intact.
                    if !self.board().is_submerged(plot) {
                        self.state.board.set_center_domains(center);
                    }
                    self.state.city_effects_changed(&[id], CityChange::Coast);
                    self.map_changed(center, true);
                }
            }
        }
        self.state.refresh_nearby_yields(plot);
        self.extraction_changed(plot);
        if old.is_water() != terrain.is_water() {
            self.state.refresh_crossings(plot);
        }
        if (old == Terrain::Mountain) != (terrain == Terrain::Mountain)
            && let Some(city) = self.board().city_owner(plot)
        {
            self.state.refresh_route_total(city);
        }
        self.map_changed(plot, true);
    }

    pub fn plant_forest(&mut self, plot: PlotId) {
        self.state.board.feature_added.insert(plot.index());
        self.set_feature(plot, Feature::Woods);
    }

    pub fn set_feature(&mut self, plot: PlotId, feature: Feature) {
        self.change_feature(plot, feature, 1);
    }

    /// The explicit XP2 RemoveFeature operation dispatches FeatureRemoved
    /// again after the terrain change. Clearing a construction site does not.
    pub fn chop_feature(&mut self, plot: PlotId) {
        self.change_feature(plot, Feature::None, 2);
    }

    pub(super) fn observe_land_use(&mut self, owner: c6_core::PlayerId, removals: i32, parks: i32) {
        for i in 0..self.state.players.slot_count() {
            let observer = c6_core::PlayerId::from_index(i);
            if observer == owner || !self.state.diplomacy.has_met(observer, owner) {
                continue;
            }
            let Some(p) = self.state.players.get(observer) else {
                continue;
            };
            match p.kind {
                crate::state::PlayerKind::Barbarian if p.alive && removals != 0 => {
                    self.record_removed_features(removals);
                }
                crate::state::PlayerKind::Major
                    if self
                        .state
                        .players
                        .get(owner)
                        .is_some_and(|o| o.kind == crate::state::PlayerKind::Major) =>
                {
                    let mut req = self.state.diplomacy.requirements(observer, owner);
                    req.feature_removals += removals;
                    req.parks_constructed += parks;
                    self.set_requirements(observer, owner, req);
                }
                _ => {}
            }
        }
    }

    fn change_feature(&mut self, plot: PlotId, feature: Feature, removals: i32) {
        self.track_volcano(plot, feature);
        if self.state.board.feature(plot) != feature
            && let Some(owner) = self.state.board.owner(plot)
        {
            // Terrain dispatches the feature index. EventManager checks the
            // forest hash before Stats checks the index, so the stock index
            // never reaches the planted-forest counter.
            self.observe_land_use(owner, removals, 0);
        }
        let old = self.state.board.feature(plot);
        if old != feature && self.state.cities.slot_count() > 0 {
            self.state.board.initialize_appeal(plot, 1);
        }
        // Terrain::Builder removes improvements listed for the outgoing
        // feature before placing its successor, including wildfire stages.
        if old != feature && old != Feature::None {
            let b = &self.state.board;
            let common = matches!(old, Feature::Woods | Feature::Rainforest | Feature::Marsh);
            if b.has_camp(plot)
                && (common || matches!(old, Feature::Floodplains | Feature::VolcanicSoil))
            {
                self.remove_camp(plot);
            } else if b.has_goody(plot)
                && (common || old == Feature::Floodplains && !b.has_meteor(plot))
            {
                self.take_goody(plot);
            } else if let Some(k) = b.improvement(plot)
                && self
                    .rules()
                    .improvement(k)
                    .valid_features
                    .iter()
                    .any(|&(f, _)| f == old)
            {
                self.remove_improvement(plot);
            }
        }
        let source = self.state.board.supplies_fresh_water(plot);
        self.state.board.feature[plot.index()] = feature;
        self.state.refresh_hazard(plot);
        if (old == Feature::GeothermalFissure) != (feature == Feature::GeothermalFissure) {
            self.nearby_amenity_buildings(plot, c6_core::BuildingKind::ThermalBath);
        }
        if old != feature
            && (matches!(old, Feature::Oasis | Feature::Lake | Feature::Ice)
                || matches!(feature, Feature::Oasis | Feature::Lake | Feature::Ice))
        {
            self.refresh_water_source(plot, source);
            for n in self
                .board()
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if let Some((id, _)) = self.state.city_at_plot(n) {
                    self.state.city_effects_changed(&[id], CityChange::Coast);
                }
            }
        }
        if old.blocks_sight() != feature.blocks_sight() && self.board().landmark(plot).is_none() {
            preserve(self, Edit::Feature(plot));
        }
        self.state.refresh_nearby_yields(plot);
        if old != feature
            && let Some(city) = self.board().city_owner(plot)
            && let Some(owner) = self.board().owner(plot)
            && let Some(player) = self.state.players().get(owner)
            && self
                .rules()
                .leader(player.leader)
                .is_some_and(|l| !l.building_feature_yields.is_empty())
        {
            self.state.reprice_structures(city);
        }
        let b = self.board();
        if (old == Feature::Ice) != (feature == Feature::Ice)
            || (b.feature_danger(plot, old) > 0) != (b.feature_danger(plot, feature) > 0)
        {
            self.state.trade_tile_changed(plot);
        } else if old.movement_surcharge() != feature.movement_surcharge()
            && b.landmark(plot).is_none()
            && !b.terrain(plot).is_water()
            && b.route_tier(plot) == c6_core::RouteTier::None
        {
            self.state.trade_price_changed(plot);
        }
        self.land_use_changed(plot, true);
    }

    fn refresh_water_source(&mut self, plot: PlotId, supplied: bool) {
        let b = &mut self.state.board;
        b.refresh_fresh_water(plot);
        if supplied != b.supplies_fresh_water(plot) {
            for neighbor in b
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if self.state.board.refresh_fresh_water(neighbor) {
                    self.land_use_changed(neighbor, true);
                }
            }
        }
    }

    pub fn set_resource(&mut self, plot: PlotId, resource: ResourceKind) {
        let i = plot.index();
        if resource != self.state.board.resource[i] {
            // Resource::Builder::UpdateRevealedAt also updates fogged tiles.
            // This is a resource-layer change, not a new sight report.
            let mut revealed = c6_core::BitMask64::EMPTY;
            if resource.is_some() {
                let def = self.rules().resource(resource);
                for (id, p) in self.state.players.iter() {
                    if p.alive && p.discovered.contains(i) && self.state.sees_resource(p, def) {
                        revealed.insert(id.index());
                    }
                }
            }
            for (id, p) in self.state.players.iter_mut() {
                if p.alive && p.discovered.contains(i) {
                    p.surveyed_without_resources.remove(i);
                    p.remembered[i].resource = if revealed.contains(id.index()) {
                        resource
                    } else {
                        ResourceKind::NONE
                    };
                }
            }
        }
        let old = self.board().resource(plot);
        self.state.board.resource[i] = resource;
        if let Some(kind) = old
            && resource != kind
        {
            self.nearby_resource_output(plot, kind);
        }
        if let Some(city) = self.board().city_owner(plot) {
            self.state.refresh_city_trade(city);
        }
        self.state.refresh_nearby_yields(plot);
        self.extraction_changed(plot);
        self.land_use_changed(plot, true);
    }

    pub fn set_natural_wonder(&mut self, plot: PlotId, wonder: NaturalWonderKind) {
        let source = self.state.board.supplies_fresh_water(plot);
        self.state.board.natural_wonder[plot.index()] = wonder;
        if self.state.cities.slot_count() > 0 {
            for p in self
                .board()
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if self.board().owner(p).is_none() {
                    self.state.border_plot(p);
                }
            }
        }
        self.state.refresh_hazard(plot);
        preserve(self, Edit::Feature(plot));
        self.refresh_water_source(plot, source);
        self.state.refresh_nearby_yields(plot);
        if let Some(id) = self.board().city_owner(plot) {
            self.state.refresh_route_total(id);
        };
        self.map_changed(plot, true);
    }
}

#[test]
fn fresh_water_tracks_local_sources_and_receiving_terrain() {
    use crate::state::{Board, GameState};
    use c6_core::Direction;

    let mut s = GameState::new(
        Board::new(5, 5, true, Terrain::Grassland),
        Default::default(),
    );
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let [lake, bank, oasis] = [14, 10, 11].map(PlotId::new);
    w.set_terrain(lake, Terrain::Coast, false);
    w.set_feature(lake, Feature::Lake);
    assert!(w.state().board().has_fresh_water(bank));
    assert!(!w.state().board().has_fresh_water(lake));
    w.set_feature(oasis, Feature::Oasis);
    w.set_feature(lake, Feature::None);
    assert!(w.state().board().has_fresh_water(bank));
    assert!(w.state().board().has_fresh_water(oasis));
    w.set_feature(oasis, Feature::None);
    assert!(!w.state().board().has_fresh_water(bank));

    let fountain = c6_rules::natural::SITES
        .iter()
        .position(|(name, _)| *name == "Fountain of Youth")
        .unwrap();
    w.set_natural_wonder(oasis, NaturalWonderKind::new(fountain as u16));
    assert!(w.state().board().has_fresh_water(oasis));
    assert!(w.state().board().has_fresh_water(bank));
    w.set_natural_wonder(oasis, NaturalWonderKind::NONE);
    assert!(!w.state().board().has_fresh_water(bank));

    w.set_terrain(bank, Terrain::Mountain, false);
    w.set_river(bank, Direction::East);
    assert!(!w.state().board().has_fresh_water(bank));
    assert!(w.state().board().has_fresh_water(oasis));
    w.set_terrain(bank, Terrain::Grassland, false);
    assert!(w.state().board().has_fresh_water(bank));
    let before = w.state().board().fresh_water.clone();
    w.recompute_fresh_water();
    assert_eq!(before, w.state().board().fresh_water);
}
