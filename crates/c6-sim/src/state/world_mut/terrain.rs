//! Changes to terrain, features and resources.
use super::WorldMut;
use crate::visibility::units::geometry::{Previous, preserve};
use c6_core::{EntityId, NaturalWonderKind, PlotId, ResourceKind};
use c6_rules::{Feature, Terrain};

impl WorldMut<'_> {
    pub fn set_terrain(&mut self, plot: PlotId, terrain: Terrain, hills: bool) {
        self.operation(|this| {
            let i = plot.index();
            let water_changed = this.state.board.terrain[i].is_water() != terrain.is_water();
            let before = crate::state::reports::SightTerrain::read(&this.state.board, plot);
            let was_land = this.state.board.terrain[i].is_passable_land();
            this.state.board.terrain[i] = terrain;
            if was_land != terrain.is_passable_land() {
                this.state.board.refresh_fresh_water(plot);
            }
            if hills {
                this.state.board.hills.insert(i);
            } else {
                this.state.board.hills.remove(i);
            }
            if before != crate::state::reports::SightTerrain::read(&this.state.board, plot) {
                preserve(this, Previous::Terrain(plot, before));
            }
            if water_changed {
                for center in this
                    .state
                    .board
                    .geometry()
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                {
                    if let Some((id, _)) = this.state.city_at_plot(center) {
                        this.state.changed(super::Change::City(id));
                        this.plot_changed(center, true);
                    }
                }
            }
            this.plot_changed(plot, true);
        })
    }

    pub fn edit_climate<R>(
        &mut self,
        edit: impl FnOnce(&mut crate::state::climate::Climate) -> R,
    ) -> R {
        self.operation(|this| {
            let result = edit(&mut this.state.climate);

            this.state.changed(super::Change::Climate);
            result
        })
    }

    pub fn plant_forest(&mut self, plot: PlotId) {
        self.operation(|this| {
            this.state.board.feature_added.insert(plot.index());
            this.set_feature(plot, Feature::Woods);
        })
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
        self.operation(|this| {
            for i in 0..this.state.players.slot_count() {
                let observer = c6_core::PlayerId::from_index(i);
                if observer == owner || !this.state.diplomacy.has_met(observer, owner) {
                    continue;
                }
                let Some(p) = this.state.players.get(observer) else {
                    continue;
                };
                match p.kind {
                    crate::state::PlayerKind::Barbarian if p.alive && removals != 0 => {
                        this.edit_climate(|climate| climate.removed_features += removals);
                    }
                    crate::state::PlayerKind::Major
                        if this
                            .state
                            .players
                            .get(owner)
                            .is_some_and(|o| o.kind == crate::state::PlayerKind::Major) =>
                    {
                        let mut req = this.state.diplomacy.requirements(observer, owner);
                        req.feature_removals += removals;
                        req.parks_constructed += parks;
                        this.set_requirements(observer, owner, req);
                    }
                    _ => {}
                }
            }
        })
    }

    fn change_feature(&mut self, plot: PlotId, feature: Feature, removals: i32) {
        self.operation(|this| {
            this.track_volcano(plot, feature);
            if this.state.board.feature(plot) != feature
                && let Some(owner) = this.state.board.owner(plot)
            {
                // Terrain dispatches the feature index. EventManager checks the
                // forest hash before Stats checks the index, so the stock index
                // never reaches the planted-forest counter.
                this.observe_land_use(owner, removals, 0);
            }
            let before = crate::state::reports::SightTerrain::read(&this.state.board, plot);
            let old = this.state.board.feature(plot);
            let source = this.state.board.supplies_fresh_water(plot);
            this.state.board.feature[plot.index()] = feature;
            if old != feature
                && (matches!(old, Feature::Oasis | Feature::Lake | Feature::Ice)
                    || matches!(feature, Feature::Oasis | Feature::Lake | Feature::Ice))
            {
                this.refresh_water_source(plot, source);
                for n in this
                    .board()
                    .geometry()
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                {
                    if let Some((id, _)) = this.state.city_at_plot(n) {
                        this.state.changed(super::Change::City(id));
                    }
                }
            }
            if before != crate::state::reports::SightTerrain::read(&this.state.board, plot) {
                preserve(this, Previous::Terrain(plot, before));
            }
            this.plot_changed(plot, true);
        })
    }

    fn refresh_water_source(&mut self, plot: PlotId, supplied: bool) {
        self.operation(|this| {
            let b = &mut this.state.board;
            b.refresh_fresh_water(plot);
            if supplied != b.supplies_fresh_water(plot) {
                for neighbor in b
                    .geometry()
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                {
                    if this.state.board.refresh_fresh_water(neighbor) {
                        this.plot_changed(neighbor, true);
                    }
                }
            }
        })
    }

    pub fn set_resource(&mut self, plot: PlotId, resource: ResourceKind) {
        self.operation(|this| {
            let i = plot.index();
            if resource != this.state.board.resource[i] {
                // Resource::Builder::UpdateRevealedAt also updates fogged tiles.
                // This is a resource-layer change, not a new sight report.
                for (_, p) in this.state.players.iter_mut() {
                    if p.alive && p.discovered.contains(i) {
                        let mapped = p.surveyed_without_resources.remove(i);
                        if p.remembered[i].resource.is_some()
                            && p.remembered[i].resource != resource
                        {
                            p.remembered[i].resource = ResourceKind::NONE;
                        } else if !mapped {
                            continue;
                        }
                    }
                }
            }
            this.state.board.resource[i] = resource;
            this.plot_changed(plot, true);
        })
    }

    pub fn set_natural_wonder(&mut self, plot: PlotId, wonder: NaturalWonderKind) {
        self.operation(|this| {
            let source = this.state.board.supplies_fresh_water(plot);
            this.state.board.natural_wonder[plot.index()] = wonder;
            this.refresh_water_source(plot, source);
            this.plot_changed(plot, true);
        })
    }
}

#[test]
fn fresh_water_tracks_local_sources_and_receiving_terrain() {
    use crate::state::{Board, GameState};
    use c6_core::Direction;

    let mut s = GameState::new(1, 1, 500, Board::new(5, 5, true, Terrain::Grassland), 0);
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
