//! Changes to terrain, features and resources.
use super::{Delta, WorldMut};
use c6_core::{EntityId, NaturalWonderKind, PlotId, ResourceKind};
use c6_rules::{Feature, Terrain};

impl WorldMut<'_> {
    pub fn set_terrain(&mut self, plot: PlotId, terrain: Terrain, hills: bool) {
        let i = plot.index();
        if self.state.board.terrain[i].is_water() != terrain.is_water() {
            for center in self
                .state
                .board
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if self.state.city_at_plot(center).is_some() {
                    self.deltas.push(Delta::PlotChanged { plot: center });
                }
            }
        }
        let before = crate::delta::SightTerrain::read(&self.state.board, plot);
        self.state.board.terrain[i] = terrain;
        if hills {
            self.state.board.hills.insert(i);
        } else {
            self.state.board.hills.remove(i);
        }
        if before != crate::delta::SightTerrain::read(&self.state.board, plot) {
            self.deltas
                .push(Delta::SightGeometryChanged { plot, before });
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn edit_climate(&mut self, update: impl FnOnce(&mut crate::climate::Climate)) {
        update(&mut self.state.climate);
        self.deltas.push(Delta::ClimateChanged);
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

    fn change_feature(&mut self, plot: PlotId, feature: Feature, removals: i32) {
        self.track_volcano(plot, feature);
        if self.state.board.feature(plot) != feature
            && let Some(owner) = self.state.board.owner(plot)
            && self.state.players.iter().any(|(id, p)| {
                p.alive
                    && p.kind == crate::PlayerKind::Barbarian
                    && id != owner
                    && self.state.diplomacy.has_met(id, owner)
            })
        {
            // Terrain dispatches the feature index. EventManager checks the
            // forest hash before Stats checks the index, so the stock index
            // never reaches the planted-forest counter.
            self.edit_climate(|c| c.removed_features += removals);
        }
        let before = crate::delta::SightTerrain::read(&self.state.board, plot);
        self.state.board.feature[plot.index()] = feature;
        if before != crate::delta::SightTerrain::read(&self.state.board, plot) {
            self.deltas
                .push(Delta::SightGeometryChanged { plot, before });
        }
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_resource(&mut self, plot: PlotId, resource: ResourceKind) {
        self.state.board.resource[plot.index()] = resource;
        self.deltas.push(Delta::PlotChanged { plot });
    }

    pub fn set_natural_wonder(&mut self, plot: PlotId, wonder: NaturalWonderKind) {
        self.state.board.natural_wonder[plot.index()] = wonder;
        self.deltas.push(Delta::PlotChanged { plot });
    }
}
