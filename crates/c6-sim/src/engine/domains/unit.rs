use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::{combat, economy, lifecycle, modifiers, movement, progression};
use c6_core::{CityId, ImprovementKind, PlotId, PromotionKind, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitOrder {
    MergeUnits {
        primary: UnitId,
        reinforcement: UnitId,
    },
    RepairRoute {
        unit: UnitId,
    },
    BuilderAction {
        builder: UnitId,
        action: crate::BuilderAction,
    },
    BuildTunnel {
        engineer: UnitId,
        mountain: PlotId,
    },
    FoundCity {
        settler: UnitId,
        name: String,
    },
    ImproveTile {
        builder: UnitId,
        improvement: ImprovementKind,
    },
    PromoteUnit {
        unit: UnitId,
        promotion: PromotionKind,
    },
    UpgradeUnit {
        unit: UnitId,
    },
    EstablishTradeRoute {
        trader: UnitId,
        destination: CityId,
    },
    ActivateGreatPerson {
        unit: UnitId,
    },
    DistrictProduction {
        unit: UnitId,
    },
    BuildRoute {
        engineer: UnitId,
    },
    ProjectProduction {
        unit: UnitId,
    },
    ImproveAdjacent {
        builder: UnitId,
        plot: PlotId,
        improvement: ImprovementKind,
    },
    BuildingProduction {
        unit: UnitId,
    },
    WonderProduction {
        unit: UnitId,
    },
    Delete {
        unit: UnitId,
    },
}

impl Dispatch<'_> {
    pub(in crate::engine) fn unit(self, command: &UnitOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        let contribute = |dispatch: Self, plan: economy::district_charge::Contribution| {
            if let Some(w) = &mut dispatch.world() {
                plan.apply(w);
            }
            Ok(())
        };
        let improve = |dispatch: Self, builder, plot, improvement| {
            if let Some(w) = &mut dispatch.world() {
                economy::apply_build_improvement(w, builder, plot, improvement);
            }
            Ok(())
        };
        match *command {
            UnitOrder::Delete { unit } => {
                if !movement::orders::can_delete(r, s, actor, unit) {
                    return Err("unit cannot be disbanded".into());
                }
                if let Some(w) = &mut self.world() {
                    // A voluntary deletion grants neither salvage nor kill credit.
                    crate::lifecycle::delete_unit(w, unit);
                }
                Ok(())
            }
            UnitOrder::BuildingProduction { unit } => {
                let plan = economy::district_charge::prepare_building(r, s, actor, unit)
                    .ok_or("cannot contribute a build charge to this building")?;
                contribute(self, plan)
            }
            UnitOrder::DistrictProduction { unit } => {
                let plan = economy::district_charge::prepare(r, s, actor, unit)
                    .ok_or("cannot contribute a build charge to this district")?;
                contribute(self, plan)
            }
            UnitOrder::ProjectProduction { unit } => {
                let plan = economy::district_charge::prepare_project(r, s, actor, unit)
                    .ok_or("cannot contribute build charges to this project")?;
                contribute(self, plan)
            }
            UnitOrder::WonderProduction { unit } => {
                let plan = economy::district_charge::prepare_wonder(r, s, actor, unit)
                    .ok_or("cannot contribute a build charge to this wonder")?;
                contribute(self, plan)
            }
            UnitOrder::MergeUnits {
                primary,
                reinforcement,
            } => {
                let merge = combat::formations::prepare(r, s, actor, primary, reinforcement)?;
                if let Some(w) = &mut self.world() {
                    let promotions = combat::formations::begin_merge(w, merge);
                    for index in promotions.iter_ones() {
                        let promotion = PromotionKind::new(index as u16);
                        if !w
                            .state()
                            .units()
                            .get(merge.primary)
                            .unwrap()
                            .has_promotion(promotion)
                        {
                            progression::choices::grant(w, merge.primary, promotion);
                        }
                    }

                    combat::formations::finish_merge(w, merge);
                }
                Ok(())
            }
            UnitOrder::ActivateGreatPerson { unit } => {
                let plan = progression::great_people::actions::prepare(sim.world(), actor, unit)
                    .ok_or("cannot activate Great Person")?;
                if let Some(w) = &mut self.world() {
                    plan.apply(w, actor);
                }
                Ok(())
            }
            UnitOrder::BuildRoute { engineer } => {
                let route =
                    economy::routes::prepare(r, s, actor, engineer).ok_or("cannot build route")?;
                if let Some(w) = &mut self.world() {
                    route.apply(w, actor);
                }
                Ok(())
            }
            UnitOrder::RepairRoute { unit } => {
                let plot =
                    economy::routes::repair(r, s, actor, unit).ok_or("cannot repair route")?;
                if let Some(w) = &mut self.world() {
                    w.set_route_pillaged(plot, false);
                    crate::movement::finish_unit_moves(w, unit);
                }
                Ok(())
            }
            UnitOrder::BuilderAction { builder, action } => {
                let plan = economy::actions::prepare_builder_action(r, s, actor, builder, action)?;
                if let Some(w) = &mut self.world() {
                    economy::actions::apply_builder_action(w, actor, plan);
                }
                Ok(())
            }
            UnitOrder::FoundCity { settler, ref name } => {
                let plot = lifecycle::can_found_city(r, s, actor, settler)?;
                if let Some(w) = &mut self.world() {
                    lifecycle::apply_found_city(w, actor, settler, plot, name.clone());
                }
                Ok(())
            }
            UnitOrder::ImproveAdjacent {
                builder,
                plot,
                improvement,
            } => {
                if !movement::infrastructure::can_build_adjacent(
                    r,
                    s,
                    actor,
                    builder,
                    plot,
                    improvement,
                ) {
                    return Err("invalid adjacent improvement or builder".into());
                }
                improve(self, builder, plot, improvement)
            }
            UnitOrder::BuildTunnel { engineer, mountain } => {
                if !movement::infrastructure::can_build_tunnel(r, s, actor, engineer, mountain) {
                    return Err("invalid tunnel site or engineer".into());
                }
                improve(self, engineer, mountain, ImprovementKind::MountainTunnel)
            }
            UnitOrder::ImproveTile {
                builder,
                improvement,
            } => {
                let plot = economy::can_build_improvement(r, s, actor, builder, improvement)?;
                improve(self, builder, plot, improvement)
            }
            UnitOrder::PromoteUnit { unit, promotion } => {
                let u = s.units().get(unit).ok_or("unknown unit")?;
                if u.owner != actor || !progression::can_promote(r, u, promotion) {
                    return Err("promotion unavailable".into());
                }
                if let Some(w) = &mut self.world() {
                    let r = w.rules();
                    let charges = |state: &crate::state::GameState, channel| {
                        modifiers::unit_bonus(r, state, state.units().get(unit).unwrap(), channel)
                    };
                    use c6_rules::Channel::{DeferredSpreadCharges, SpreadCharges};
                    let old = charges(w.state(), SpreadCharges);
                    let deferred = charges(w.state(), DeferredSpreadCharges);
                    // SetPromotion updates sight before Promote releases the XP
                    // lock. Reveals from the new sight cannot earn the next level.
                    progression::choices::set(w, unit, promotion);

                    w.set_unit_promotion_choices(unit, None);
                    w.set_unit_level(unit, w.unit(unit).level.saturating_add(1));
                    if r.unit(w.unit(unit).kind).is_combat() {
                        w.heal_unit(unit, 50);
                    };
                    if matches!(
                        r.promotion(promotion).unit_class,
                        c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Apostle
                    ) {
                        progression::choices::selected(w, actor, promotion);
                    }
                    if w.state().unit_grants(unit).stored_promotions > 0 {
                        w.spend_stored_unit_promotion(unit);
                        if r.promotion(promotion).unit_class == c6_rules::UnitClass::Apostle {
                            progression::choices::offer(w, unit);
                        } else {
                            progression::experience::promote(w, unit);
                        }
                    }
                    // XP2 starts at level one. Unit.level counts earned promotions.
                    if w.state().units().get(unit).unwrap().level == 4 {
                        progression::ages::record(w, actor, progression::ages::Moment::Veteran);
                    }
                    let earned = charges(w.state(), DeferredSpreadCharges) - deferred;
                    if earned > 0 {
                        w.set_unit_deferred_charges(
                            unit,
                            w.state()
                                .unit_grants(unit)
                                .deferred_charges
                                .saturating_add(earned as u8),
                        );
                    }
                    let extra = charges(w.state(), SpreadCharges) - old;
                    if extra > 0 {
                        w.set_unit_charges(unit, w.unit(unit).charges.saturating_add(extra as u8));
                    }
                    if w.state().players().get(actor).unwrap().leader
                        != Some(c6_rules::Leader::SimonBolivar)
                    {
                        movement::finish_preserving_activity(w, unit);
                    }
                }
                Ok(())
            }
            UnitOrder::UpgradeUnit { unit } => {
                let up = economy::actions::prepare_upgrade(r, s, actor, unit)?;
                if let Some(w) = &mut self.world() {
                    economy::actions::apply_upgrade(w, actor, up);
                }
                Ok(())
            }
            UnitOrder::EstablishTradeRoute {
                trader,
                destination,
            } => {
                let route = economy::trade::prepare_route(r, s, actor, trader, destination)?;
                if let Some(w) = &mut self.world() {
                    economy::trade::apply_establish_route(w, route);
                }
                Ok(())
            }
        }
    }
}
