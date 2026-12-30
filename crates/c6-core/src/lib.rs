//! Low-level deterministic primitives for c6-engine:
//! dense typed IDs, fixed-point values, bitsets, tombstoned entity stores,
//! precomputed hex geometry, and split PRNG streams.

pub mod bitset;
pub mod fixed;
pub mod hex;
pub mod ids;
pub mod rng;
mod stock_rng;
pub mod store;

pub use bitset::{BitMask64, BitMask128, BitMask192, BitSet};
pub use fixed::{MovementPoints, Precise, Q8, RouteTier, Yields};
pub use hex::{Direction, HexCoord, HexGeometry};
pub use ids::{
    BeliefId, BuildingKind, CityId, CivicKind, DistrictId, DistrictKind, EntityId, EscortId,
    GovernmentKind, ImprovementKind, NaturalWonderKind, PlayerId, PlotId, PolicyKind, ProjectKind,
    PromotionKind, ReligionId, ResourceKind, TeamId, TechKind, TradeRouteId, TribeId, UnitId,
    UnitKind, WonderKind,
};
pub use rng::{Rng, RngStreams};
pub use stock_rng::StockRng;
pub use store::EntityStore;
