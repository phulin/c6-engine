//! Saved observations and ordered command reports.
use c6_core::{CityId, DistrictId, PlayerId, PlotId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResearchCompletion {
    Technology {
        player: PlayerId,
        tech: c6_core::TechKind,
    },
    Civic {
        player: PlayerId,
        civic: c6_core::CivicKind,
    },
}

/// Improvements are stored in separate board layers but form one
/// improvement-type check for a scouting unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightImprovement {
    pub kind: c6_core::ImprovementKind,
    pub pillaged: bool,
    pub camp: bool,
    pub goody: bool,
}

impl SightImprovement {
    pub fn read(b: &crate::state::Board, p: PlotId) -> Self {
        Self {
            kind: b.improvement(p).unwrap_or(c6_core::ImprovementKind::NONE),
            pillaged: b.is_improvement_pillaged(p),
            camp: b.has_camp(p),
            goody: b.has_goody(p),
        }
    }

    pub fn remember(self, m: &mut crate::state::RememberedPlot) {
        m.improvement = self.kind;
        m.improvement_pillaged = self.pillaged;
        m.navigation &= !crate::state::RememberedPlot::BARBARIAN_CAMP;
        if self.camp {
            m.navigation |= crate::state::RememberedPlot::BARBARIAN_CAMP;
        }
    }

    pub fn present(self) -> bool {
        self.kind.is_some() || self.camp || self.goody
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightTerrain {
    pub terrain: c6_rules::Terrain,
    pub hills: bool,
    pub feature: c6_rules::Feature,
}

impl SightTerrain {
    pub fn read(b: &crate::state::Board, p: PlotId) -> Self {
        Self {
            terrain: b.terrain(p),
            hills: b.is_hills(p),
            feature: b.feature(p),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SightDistrict {
    pub id: DistrictId,
    pub city: CityId,
    pub kind: c6_core::DistrictKind,
    pub completed: bool,
    pub active: bool,
    pub garrison: bool,
}

impl SightDistrict {
    pub fn elevated(self, r: &c6_rules::CompiledRules) -> bool {
        let def = r.district(self.kind);
        def.role == c6_rules::DistrictRole::Center || def.defensible && self.active && self.garrison
    }
}

impl From<&crate::state::District> for SightDistrict {
    fn from(d: &crate::state::District) -> Self {
        Self {
            id: d.id,
            city: d.city,
            kind: d.kind,
            completed: d.completed,
            active: d.completed && !d.pillaged,
            garrison: d.max_hp > 0,
        }
    }
}

/// Only retained when the placement footprint differs from current geometry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacedSight {
    pub owner: PlayerId,
    pub member: crate::state::UnitInstance,
    pub origin: PlotId,
    pub range: u32,
    pub through: bool,
    pub kind: c6_core::UnitKind,
    pub plots: Box<[(PlotId, bool)]>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllianceSight {
    None,
    Trait,
    Shared,
}

impl AllianceSight {
    pub fn resolve(self, has_trait: impl FnOnce() -> bool) -> bool {
        match self {
            Self::None => false,
            Self::Shared => true,
            Self::Trait => has_trait(),
        }
    }
}
