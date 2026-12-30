use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, GameEvent};
use crate::{combat, economy, lifecycle, modifiers, movement, progression};
use c6_core::{CityId, ImprovementKind, PlayerId, PlotId, PromotionKind, UnitId};
use crate::state::Unit;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitOrder {
    NameUnit {
        unit: UnitId,
        name: String,
    },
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
    DismissPromotionNotice,
}

impl Dispatch<'_> {
    pub(in crate::engine) fn unit(
        self,
        actor: PlayerId,
        command: &UnitOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s, rt, ids) = (sim.rules(), &sim.state, &sim.runtime, sim.stock_ids);
        let contribute = |dispatch: Self, plan: economy::district_charge::Contribution| {
            dispatch.edit(|r, w, events| {
                if let Some(item) = plan.apply(r, w) {
                    events.push(GameEvent::ProductionCompleted {
                        city: plan.city,
                        item,
                    });
                }
            })
        };
        let improve = |dispatch: Self, builder, plot, improvement| {
            dispatch.edit(|r, w, _| {
                economy::apply_build_improvement(r, ids, w, builder, plot, improvement);
            })
        };
        match *command {
            UnitOrder::DismissPromotionNotice => {
                s.promotion_notice(actor)
                    .next()
                    .ok_or("no promotion notice")?;
                self.edit(|_, w, _| w.dismiss_promotion_notice(actor))
            }
            UnitOrder::NameUnit { unit, ref name } => {
                if name.is_empty() || !progression::can_name_unit(r, s, actor, unit) {
                    return Err("cannot name this unit".into());
                }
                self.apply(|sim, _| sim.name_unit(actor, unit, name.clone()))
            }
            UnitOrder::Delete { unit } => {
                if !movement::orders::can_delete(r, s, actor, unit) {
                    return Err("unit cannot be disbanded".into());
                }
                self.edit(|r, w, events| {
                    // A voluntary deletion grants neither salvage nor kill credit.
                    crate::lifecycle::delete_unit(r, w, unit);
                    events.push(GameEvent::UnitDisbanded {
                        player: actor,
                        unit,
                    });
                })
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
                self.edit(|r, w, events| {
                    let promotions = combat::formations::begin_merge(r, w, merge);
                    for index in promotions.iter_ones() {
                        let promotion = PromotionKind::new(index as u16);
                        if !w
                            .state()
                            .units()
                            .get(merge.primary)
                            .unwrap()
                            .has_promotion(promotion)
                        {
                            progression::choices::grant(r, w, merge.primary, promotion);
                        }
                    }

                    combat::formations::finish_merge(r, w, merge);
                    events.push(GameEvent::UnitsMerged {
                        primary: merge.primary,
                        reinforcement: merge.reinforcement,
                        formation: merge.formation,
                    });
                })
            }
            UnitOrder::ActivateGreatPerson { unit } => {
                let plan = progression::great_people::actions::prepare(ids, r, s, rt, actor, unit)
                    .ok_or("cannot activate Great Person")?;
                self.edit(|r, w, events| plan.apply(r, ids, w, actor, events))
            }
            UnitOrder::BuildRoute { engineer } => {
                let route = economy::routes::prepare(r, ids, s, actor, engineer)
                    .ok_or("cannot build route")?;
                self.edit(|r, w, _| route.apply(r, ids, w, actor))
            }
            UnitOrder::RepairRoute { unit } => {
                let plot =
                    economy::routes::repair(r, s, actor, unit).ok_or("cannot repair route")?;
                self.edit(|_, w, _| {
                    w.set_route_pillaged(plot, false);
                    crate::movement::finish_unit_moves(w, unit);
                })
            }
            UnitOrder::BuilderAction { builder, action } => {
                let plan = economy::actions::prepare_builder_action(r, s, actor, builder, action)?;
                self.edit(|r, w, events| {
                    use crate::state::reports::{BuilderChange, BuilderReport};
                    // XP2 reports the operation before clearing the site. A
                    // harvest may complete production in this same command.
                    let plot = plan.plot;
                    let operation = match plan.action {
                        crate::BuilderAction::RemoveFeature => {
                            Some(BuilderChange::RemoveFeature { plot })
                        }
                        crate::BuilderAction::HarvestResource => {
                            Some(BuilderChange::HarvestResource { plot })
                        }
                        _ => None,
                    };
                    if let Some(change) = operation {
                        events.push(GameEvent::Builder(BuilderReport {
                            player: actor,
                            unit: plan.builder,
                            change,
                        }));
                    }

                    let city = plan.city;
                    if let Some(item) = economy::actions::apply_builder_action(r, w, actor, plan) {
                        events.push(GameEvent::ProductionCompleted { city, item });
                    }
                })
            }
            UnitOrder::FoundCity { settler, ref name } => {
                let plot = lifecycle::can_found_city(r, s, actor, settler)?;
                self.edit(|r, w, events| {
                    let city_id =
                        lifecycle::apply_found_city(r, ids, w, actor, settler, plot, name.clone());
                    events.push(GameEvent::CityFounded {
                        city: city_id,
                        owner: actor,
                        plot,
                    });
                })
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
                improve(self, engineer, mountain, ids.mountain_tunnel)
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
                self.edit(|r, w, _| {
                    let charges = |state: &crate::state::GameState, channel| {
                        modifiers::unit_bonus(r, state, state.units().get(unit).unwrap(), channel)
                    };
                    use c6_rules::Channel::{DeferredSpreadCharges, SpreadCharges};
                    let old = charges(w.state(), SpreadCharges);
                    let deferred = charges(w.state(), DeferredSpreadCharges);
                    // SetPromotion updates sight before Promote releases the XP
                    // lock. Reveals from the new sight cannot earn the next level.
                    progression::choices::set(r, w, unit, promotion);

                    w.edit_unit(unit, |u| {
                        u.promotion_choices = None;
                        u.level = u.level.saturating_add(1);
                        if r.unit(u.kind).is_combat() {
                            u.hp = (u.hp + 50).min(Unit::MAX_HP);
                        }
                    });
                    if matches!(
                        r.promotion(promotion).unit_class,
                        c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Apostle
                    ) {
                        progression::choices::selected(w, actor, promotion);
                    }
                    if w.state().unit_grants(unit).stored_promotions > 0 {
                        w.edit_unit_grants(unit, |g| g.stored_promotions -= 1);
                        if r.promotion(promotion).unit_class == c6_rules::UnitClass::Apostle {
                            progression::choices::offer(r, w, unit);
                        } else {
                            progression::experience::promote(r, w, unit);
                        }
                    }
                    // XP2 starts at level one. Unit.level counts earned promotions.
                    if w.state().units().get(unit).unwrap().level == 4 {
                        progression::ages::record_with_rules(
                            r,
                            w,
                            actor,
                            progression::ages::Moment::Veteran,
                        );
                    }
                    let earned = charges(w.state(), DeferredSpreadCharges) - deferred;
                    if earned > 0 {
                        w.edit_unit_grants(unit, |g| {
                            g.deferred_charges = g.deferred_charges.saturating_add(earned as u8)
                        });
                    }
                    let extra = charges(w.state(), SpreadCharges) - old;
                    if extra > 0 {
                        w.edit_unit(unit, |u| u.charges = u.charges.saturating_add(extra as u8));
                    }
                    movement::finish_preserving_activity(w, unit);
                })
            }
            UnitOrder::UpgradeUnit { unit } => {
                let up = economy::actions::prepare_upgrade(r, s, actor, unit)?;
                self.edit(|r, w, events| {
                    let replacement = economy::actions::apply_upgrade(r, w, actor, up);
                    events.push(GameEvent::UnitUpgraded {
                        previous: up.unit,
                        replacement,
                    });
                })
            }
            UnitOrder::EstablishTradeRoute {
                trader,
                destination,
            } => {
                let route = economy::trade::prepare_route(r, s, actor, trader, destination)?;
                self.edit(|r, w, _| {
                    economy::trade::apply_establish_route(r, ids, w, route);
                })
            }
        }
    }
}
