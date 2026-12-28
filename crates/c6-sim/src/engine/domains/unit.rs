use crate::engine::{CommandError, GameEvent, Simulator};
use crate::{combat, economy, lifecycle, modifiers, movement, progression};
use c6_core::{CityId, ImprovementKind, MovementPoints, PlayerId, PlotId, PromotionKind, UnitId};
use c6_state::Unit;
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

pub(in crate::engine) enum Plan {
    DismissPromotionNotice,
    NameUnit(UnitId, String),
    Delete(UnitId),
    ActivateGreatPerson(crate::progression::great_people::actions::Activation),
    Merge(combat::formations::Merge),
    RepairRoute(UnitId, PlotId),
    BuildRoute(economy::routes::BuildRoute),
    BuilderAction(economy::actions::BuilderPlan),
    Contribution(economy::district_charge::Contribution),
    FoundCity {
        settler: UnitId,
        plot: PlotId,
        name: String,
    },
    ImproveTile {
        builder: UnitId,
        plot: PlotId,
        improvement: ImprovementKind,
    },
    Promote {
        unit: UnitId,
        promotion: PromotionKind,
    },
    Upgrade(economy::actions::UpgradePlan),
    EstablishTradeRoute(c6_state::TradeRoute),
}

impl Simulator {
    // ChangeSightRange and SetCanSeeThroughFeatures update the map
    // synchronously during SetPromotion, before any subsequent grants.
    fn promotion_sight(&mut self, promotion: PromotionKind) {
        use c6_rules::{Channel, ModifierOp, RuleFlag};
        if self.rules.promotion(promotion).modifiers.iter().any(|m| {
            m.channel == Channel::SightRange
                || matches!(m.op, ModifierOp::SetFlag(RuleFlag::SeeThroughFeatures))
        }) {
            self.publish_sight();
        }
    }

    pub(in crate::engine) fn prepare_unit(
        &self,
        actor: PlayerId,
        command: &UnitOrder,
    ) -> Result<Plan, CommandError> {
        match command {
            UnitOrder::DismissPromotionNotice => self
                .state
                .promotion_notice(actor)
                .next()
                .map(|_| Plan::DismissPromotionNotice)
                .ok_or_else(|| CommandError::Rule("no promotion notice".into())),
            UnitOrder::NameUnit { unit, name } => {
                if name.is_empty()
                    || !progression::can_name_unit(&self.rules, &self.state, actor, *unit)
                {
                    return Err(CommandError::Rule("cannot name this unit".into()));
                }
                Ok(Plan::NameUnit(*unit, name.clone()))
            }
            UnitOrder::BuildingProduction { unit } => {
                economy::district_charge::prepare_building(&self.rules, &self.state, actor, *unit)
                    .map(Plan::Contribution)
                    .ok_or_else(|| {
                        CommandError::Rule(
                            "cannot contribute a build charge to this building".into(),
                        )
                    })
            }
            UnitOrder::WonderProduction { unit } => {
                economy::district_charge::prepare_wonder(&self.rules, &self.state, actor, *unit)
                    .map(Plan::Contribution)
                    .ok_or_else(|| {
                        CommandError::Rule("cannot contribute a build charge to this wonder".into())
                    })
            }
            UnitOrder::Delete { unit } => {
                movement::orders::can_delete(&self.rules, &self.state, actor, *unit)
                    .then_some(Plan::Delete(*unit))
                    .ok_or_else(|| CommandError::Rule("unit cannot be disbanded".into()))
            }
            UnitOrder::ProjectProduction { unit } => {
                economy::district_charge::prepare_project(&self.rules, &self.state, actor, *unit)
                    .map(Plan::Contribution)
                    .ok_or_else(|| {
                        CommandError::Rule("cannot contribute build charges to this project".into())
                    })
            }
            UnitOrder::DistrictProduction { unit } => {
                economy::district_charge::prepare(&self.rules, &self.state, actor, *unit)
                    .map(Plan::Contribution)
                    .ok_or_else(|| {
                        CommandError::Rule(
                            "cannot contribute a build charge to this district".into(),
                        )
                    })
            }
            UnitOrder::MergeUnits {
                primary,
                reinforcement,
            } => combat::formations::prepare(
                &self.rules,
                &self.state,
                actor,
                *primary,
                *reinforcement,
            )
            .map(Plan::Merge)
            .map_err(|e| CommandError::Rule(e.into())),
            UnitOrder::ActivateGreatPerson { unit } => progression::great_people::actions::prepare(
                self.stock_ids,
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
            )
            .map(Plan::ActivateGreatPerson)
            .ok_or_else(|| CommandError::Rule("cannot activate Great Person".into())),
            UnitOrder::BuildRoute { engineer } => {
                economy::routes::prepare(&self.rules, self.stock_ids, &self.state, actor, *engineer)
                    .map(Plan::BuildRoute)
                    .ok_or_else(|| CommandError::Rule("cannot build route".into()))
            }
            UnitOrder::RepairRoute { unit } => {
                economy::routes::repair(&self.rules, &self.state, actor, *unit)
                    .map(|plot| Plan::RepairRoute(*unit, plot))
                    .ok_or_else(|| CommandError::Rule("cannot repair route".into()))
            }
            UnitOrder::BuilderAction { builder, action } => {
                economy::actions::prepare_builder_action(
                    &self.rules,
                    &self.state,
                    actor,
                    *builder,
                    *action,
                )
                .map(Plan::BuilderAction)
                .map_err(|m| CommandError::Rule(m.into()))
            }
            UnitOrder::ImproveAdjacent {
                builder,
                plot,
                improvement,
            } => {
                if !movement::infrastructure::can_build_adjacent(
                    &self.rules,
                    &self.state,
                    actor,
                    *builder,
                    *plot,
                    *improvement,
                ) {
                    return Err(CommandError::Rule(
                        "invalid adjacent improvement or builder".into(),
                    ));
                }
                Ok(Plan::ImproveTile {
                    builder: *builder,
                    plot: *plot,
                    improvement: *improvement,
                })
            }
            UnitOrder::BuildTunnel { engineer, mountain } => {
                if !movement::infrastructure::can_build_tunnel(
                    &self.rules,
                    &self.state,
                    actor,
                    *engineer,
                    *mountain,
                ) {
                    return Err(CommandError::Rule("invalid tunnel site or engineer".into()));
                }
                Ok(Plan::ImproveTile {
                    builder: *engineer,
                    plot: *mountain,
                    improvement: self.stock_ids.mountain_tunnel,
                })
            }
            UnitOrder::FoundCity { settler, name } => {
                let plot = lifecycle::can_found_city(&self.rules, &self.state, actor, *settler)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundCity {
                    settler: *settler,
                    plot,
                    name: name.clone(),
                })
            }
            UnitOrder::ImproveTile {
                builder,
                improvement,
            } => {
                let plot = economy::can_build_improvement(
                    &self.rules,
                    &self.state,
                    actor,
                    *builder,
                    *improvement,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::ImproveTile {
                    builder: *builder,
                    plot,
                    improvement: *improvement,
                })
            }
            UnitOrder::PromoteUnit { unit, promotion } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor || !progression::can_promote(&self.rules, u, *promotion) {
                    return Err(CommandError::Rule("promotion unavailable".into()));
                }
                Ok(Plan::Promote {
                    unit: *unit,
                    promotion: *promotion,
                })
            }
            UnitOrder::UpgradeUnit { unit } => {
                let up = economy::actions::prepare_upgrade(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Upgrade(up))
            }
            UnitOrder::EstablishTradeRoute {
                trader,
                destination,
            } => {
                let route = economy::trade::prepare_route(
                    &self.rules,
                    &self.state,
                    actor,
                    *trader,
                    *destination,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::EstablishTradeRoute(route))
            }
        }
    }

    pub(in crate::engine) fn apply_unit(
        &mut self,
        actor: PlayerId,
        plan: Plan,
        events: &mut Vec<GameEvent>,
    ) {
        match plan {
            Plan::DismissPromotionNotice => self
                .state
                .world_mut(&mut self.deltas)
                .dismiss_promotion_notice(actor),
            Plan::NameUnit(unit, name) => self.name_unit(actor, unit, name),
            Plan::Delete(unit) => {
                // A voluntary deletion grants neither salvage nor kill credit.
                crate::lifecycle::delete_unit(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    unit,
                );
                events.push(GameEvent::UnitDisbanded {
                    player: actor,
                    unit,
                });
            }
            Plan::Merge(merge) => {
                let promotions = combat::formations::begin_merge(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    merge,
                );
                for index in promotions.iter_ones() {
                    let promotion = PromotionKind::new(index as u16);
                    if !self
                        .state
                        .units()
                        .get(merge.primary)
                        .unwrap()
                        .has_promotion(promotion)
                    {
                        progression::choices::grant(
                            &self.rules,
                            &mut self.state.world_mut(&mut self.deltas),
                            merge.primary,
                            promotion,
                        );
                        self.promotion_sight(promotion);
                    }
                }
                let mut world = self.state.world_mut(&mut self.deltas);
                combat::formations::finish_merge(&mut world, merge);
                events.push(GameEvent::UnitsMerged {
                    primary: merge.primary,
                    reinforcement: merge.reinforcement,
                    formation: merge.formation,
                });
            }
            Plan::ActivateGreatPerson(plan) => plan.apply(
                &self.rules,
                self.stock_ids,
                &mut self.state.world_mut(&mut self.deltas),
                &self.runtime,
                actor,
                events,
            ),
            Plan::Contribution(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(item) = plan.apply(&self.rules, &mut world, &self.runtime) {
                    events.push(GameEvent::ProductionCompleted {
                        city: plan.city,
                        item,
                    });
                }
            }
            Plan::BuildRoute(route) => route.apply(
                &self.rules,
                self.stock_ids,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            ),
            Plan::RepairRoute(unit, plot) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.set_route_pillaged(plot, false);
                world.edit_unit(unit, |u| {
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
            }
            Plan::BuilderAction(plan) => {
                use c6_state::delta::{BuilderChange, BuilderReport};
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
                let mut world = self.state.world_mut(&mut self.deltas);
                let city = plan.city;
                if let Some(item) = economy::actions::apply_builder_action(
                    &self.rules,
                    &mut world,
                    &self.runtime,
                    actor,
                    plan,
                ) {
                    events.push(GameEvent::ProductionCompleted { city, item });
                }
            }
            Plan::FoundCity {
                settler,
                plot,
                name,
            } => {
                let city_id = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    lifecycle::apply_found_city(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        settler,
                        plot,
                        name,
                    )
                };
                events.push(GameEvent::CityFounded {
                    city: city_id,
                    owner: actor,
                    plot,
                });
            }
            Plan::ImproveTile {
                builder,
                plot,
                improvement,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::apply_build_improvement(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    builder,
                    plot,
                    improvement,
                );
            }
            Plan::Promote { unit, promotion } => {
                let charges = |rules: &c6_rules::CompiledRules,
                               state: &c6_state::GameState,
                               channel| {
                    modifiers::unit_bonus(rules, state, state.units().get(unit).unwrap(), channel)
                };
                use c6_rules::Channel::{DeferredSpreadCharges, SpreadCharges};
                let old = charges(&self.rules, &self.state, SpreadCharges);
                let deferred = charges(&self.rules, &self.state, DeferredSpreadCharges);
                // SetPromotion updates sight before Promote releases the XP
                // lock. Reveals from the new sight cannot earn the next level.
                progression::choices::set(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    unit,
                    promotion,
                );
                self.promotion_sight(promotion);
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.promotion_choices = None;
                    u.level = u.level.saturating_add(1);
                    if self.rules.unit(u.kind).is_combat() {
                        u.hp = (u.hp + 50).min(Unit::MAX_HP);
                    }
                    // FinishMoves preserves end-of-turn healing eligibility.
                    // Moving or attacking earlier still prevents recovery.
                    u.movement = MovementPoints::ZERO;
                });
                if matches!(
                    self.rules.promotion(promotion).unit_class,
                    c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Apostle
                ) {
                    progression::choices::selected(&mut world, actor, promotion);
                }
                if world.state().unit_grants(unit).stored_promotions > 0 {
                    world.edit_unit_grants(unit, |g| g.stored_promotions -= 1);
                    if self.rules.promotion(promotion).unit_class == c6_rules::UnitClass::Apostle {
                        progression::choices::offer(&self.rules, &mut world, unit);
                    } else {
                        progression::experience::promote(&self.rules, &mut world, unit);
                    }
                }
                // XP2 starts at level one. Unit.level counts earned promotions.
                if world.state().units().get(unit).unwrap().level == 4 {
                    progression::ages::record_with_rules(
                        &self.rules,
                        &mut world,
                        actor,
                        progression::ages::Moment::Veteran,
                    );
                }
                let earned = charges(&self.rules, world.state(), DeferredSpreadCharges) - deferred;
                if earned > 0 {
                    world.edit_unit_grants(unit, |g| {
                        g.deferred_charges = g.deferred_charges.saturating_add(earned as u8)
                    });
                }
                let extra = charges(&self.rules, world.state(), SpreadCharges) - old;
                if extra > 0 {
                    world.edit_unit(unit, |u| u.charges = u.charges.saturating_add(extra as u8));
                }
            }
            Plan::Upgrade(up) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let replacement =
                    economy::actions::apply_upgrade(&self.rules, &mut world, actor, up);
                events.push(GameEvent::UnitUpgraded {
                    previous: up.unit,
                    replacement,
                });
            }
            Plan::EstablishTradeRoute(route) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::trade::apply_establish_route(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    route,
                );
            }
        }
    }
}
