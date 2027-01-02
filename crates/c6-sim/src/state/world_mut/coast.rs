use super::{PlotId, WorldMut};
use crate::state::climate::Lowland;
use c6_core::{EntityId, RouteTier, WonderKind};
use c6_rules::ModifierSource;

impl WorldMut<'_> {
    pub fn clear_cliff(&mut self, a: PlotId, dir: c6_core::Direction) {
        if self.state.board.has_cliff_edge(a, dir)
            && let Some(b) = self.state.board.geometry.neighbor(a, dir)
        {
            self.state.board.cliff_mask[a.index()] &= !dir.bit();
            self.state.board.cliff_mask[b.index()] &= !dir.opposite().bit();
            self.land_use_changed(a, true);
            self.land_use_changed(b, true);
        }
    }

    pub fn set_lowland(&mut self, plot: PlotId, lowland: Lowland) {
        if self.state.board.lowland(plot).is_none() {
            self.state.board.lowland_order.push(plot);
        }
        self.state.board.lowlands[plot.index()] = Some(lowland);
        self.land_use_changed(plot, true);
    }

    pub fn set_flooded(&mut self, plot: PlotId, value: bool) {
        let board = &mut self.state.board;
        if board.lowland(plot).is_none() || board.is_submerged(plot) {
            return;
        }
        if value {
            board.flooded.insert(plot.index());
        } else {
            board.flooded.remove(plot.index());
        }
        self.land_use_changed(plot, true);
    }

    pub fn submerge_lowland(&mut self, plot: PlotId) {
        let b = &mut self.state.board;
        if b.lowland(plot).is_none() {
            return;
        }
        // Nan Madol tests each district when its modifier attaches.
        // Submerging adjacent land does not repeat that test (Windows 52, T394).
        for p in b
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            let b = self.state.board();
            if !b.has_structure(p) || crate::modifiers::on_or_adjacent_to_coast(self.state, p) {
                continue;
            }
            // The Lighthouse tests the center's shoreline when it attaches.
            // A later flood does not grant its coastal housing (55, T384).
            let lighthouse = c6_core::BuildingKind::Lighthouse;
            if b.city_owner(p)
                .and_then(|id| self.state.cities.get(id))
                .is_some_and(|c| c.plot == p && c.has_operating_building(lighthouse))
            {
                self.state
                    .board
                    .pre_flood_effects
                    .push((p, ModifierSource::Building(lighthouse)));
            }
            if let Some(owner) = self.state.board.owner(p)
                && self
                    .state
                    .has_city_state_bonus(owner, c6_rules::CityState::NanMadol)
            {
                self.state.board.inland_districts.push((owner, p));
            }
        }
        if let Some(owner) = self.state.board.owner(plot)
            && self
                .state
                .has_city_state_bonus(owner, c6_rules::CityState::Auckland)
        {
            self.state.board.inland_auckland.push((owner, plot));
        }
        // Mother Russia checks terrain when the plot becomes owned.
        // Submergence preserves that grant until the plot changes hands.
        if self.state.board.terrain(plot) == c6_rules::Terrain::Tundra
            && self
                .state
                .board
                .owner(plot)
                .and_then(|id| self.state.players().get(id))
                .and_then(|p| self.state.rules().leader(p.leader))
                .is_some_and(|l| l.civilization == c6_rules::Civilization::Russia)
        {
            self.state.board.retained_tundra.push(plot);
        }
        // The terrain test keeps its result until reattachment. Save
        // the active land grants before the tile turns into coast
        // (Windows 68, T416 and 69, T456).
        if let Some(owner) = self.state.board.owner(plot) {
            let mut ctx = crate::modifiers::Evaluation::for_player(self.state, owner);
            ctx.plot = Some(plot);
            let land = ctx
                .matching(c6_rules::TargetKind::Plot, c6_rules::Channel::YieldFlat)
                .find(|m| {
                    matches!(
                        m.source,
                        ModifierSource::Wonder(WonderKind::Petra | WonderKind::StBasilsCathedral)
                    )
                })
                .map(|m| m.source);
            if let Some(source) = land {
                self.state.board.pre_flood_effects.push((plot, source));
            }
        }
        let mausoleum = WonderKind::HalicarnassusMausoleum;
        if let Some(city) = self.state.operating_wonder_city(mausoleum)
            && self.state.board.city_owner(plot) == Some(city)
        {
            self.state
                .board
                .pre_flood_effects
                .push((plot, ModifierSource::Wonder(mausoleum)));
        }
        let b = &mut self.state.board;
        b.flooded.remove(plot.index());
        // The terrain requirement belongs to each building's existing
        // plot effect. A later Lighthouse can still benefit from this tile.
        if let Some(city) = b.city_owner(plot).and_then(|id| self.state.cities.get(id)) {
            use c6_core::BuildingKind::*;
            for kind in [Lighthouse, Shipyard, Seaport, Aquarium, StaveChurch] {
                if city.has_operating_building(kind) {
                    b.pre_flood_effects
                        .push((plot, ModifierSource::Building(kind)));
                }
            }
        }
        b.submerged.insert(plot.index());
        b.submerged_land_domain.insert(plot.index());
        self.map_changed(plot, true);
    }

    /// Land converted to water loses every incident river and cliff.
    pub fn remove_coastal_edges(&mut self, plot: PlotId) {
        for dir in c6_core::Direction::ALL {
            let b = &mut self.state.board;
            if let Some(n) = b.geometry.neighbor(plot, dir) {
                let bit = dir.opposite().bit();
                if (b.river_mask[n.index()] | b.cliff_mask[n.index()]) & bit != 0 {
                    b.river_mask[n.index()] &= !bit;
                    b.cliff_mask[n.index()] &= !bit;
                    self.state.refresh_nearby_yields(n);
                    self.land_use_changed(n, true);
                }
            }
        }
        let b = &mut self.state.board;
        b.river_mask[plot.index()] = 0;
        b.cliff_mask[plot.index()] = 0;
        // Terrain::Builder clears crossings, but the river manager retains
        // its generated edge pairs and floodplain indices. A neighboring
        // inland bank still floods and counts its original edges for Dams.
        self.state.refresh_nearby_yields(plot);
        self.land_use_changed(plot, true);
    }

    pub fn set_route_pillaged(&mut self, plot: PlotId, value: bool) {
        let board = &mut self.state.board;
        if board.is_route_pillaged(plot) == value {
            return;
        }
        if value {
            board.route_pillaged.insert(plot.index());
        } else {
            board.route_pillaged.remove(plot.index());
        }
        if board.route_tier(plot) == RouteTier::Railroad {
            self.state.refresh_crossings(plot);
        };
        self.land_use_changed(plot, true);
    }
}
