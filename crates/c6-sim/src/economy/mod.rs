//! City & empire economy: plot/city yields, housing, amenities, citizen assignment,
//! growth, border expansion, production queues, purchasing, trade routes, upgrades, and pillaging.

pub mod actions;
pub(crate) mod borders;
pub use borders::border_turns;
pub mod citizens;
mod successors;
pub use citizens::reassign_citizens;
pub use successors::available_upgrade;
mod adjacency;
pub(crate) mod building_policies;
pub use adjacency::district_adjacency_yields;
pub mod coastal_raid;
pub(crate) mod congress;
pub mod construction;
mod culture_bomb;
pub(crate) mod defenses;
pub mod district_charge;
pub(crate) mod district_loss;
pub(crate) mod purchases;
#[cfg(test)]
pub(crate) use purchases::purchase;
pub use purchases::{Currency, faith_district_cost};
pub(crate) mod district_cost;
pub(crate) mod envoys;
pub mod luxuries;
mod placement;
pub use placement::{
    can_train_naval, forecast as forecast_district_terrain, valid as valid_district_terrain,
};
pub mod power;
mod production;
#[cfg(test)]
pub(crate) use production::construction_218::compare_construction_tables;
pub use production::{
    building_progress_q8, forecast_turns, production_turns, production_turns_q8,
    production_turns_with_bonus,
};
pub mod queue;
mod regional;
mod requests;
pub mod routes;
pub mod settlement;
mod sites;
pub use requests::construction_target;
pub mod stockpile;
pub mod trade;
pub mod treasury;
mod zoning;
pub use sites::{
    DistrictCapacity, district_capacity, district_limit_allows, district_sites, wonder_plots,
    wonder_sites,
};
pub use zoning::district_progress_q8;
pub(crate) mod wonder_construction;
mod wonder_sites;
pub(crate) mod wonders;
pub mod yields;

pub use construction::*;
pub use settlement::*;
pub use stockpile::collect_strategic_resources;
pub use yields::*;
