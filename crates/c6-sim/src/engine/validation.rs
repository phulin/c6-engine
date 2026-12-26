//! Read-only command validation and plan construction.

use super::commands::Plan;
use super::{Command, CommandError, Obligation, Simulator};
use crate::combat::strikes::{self, Site};
use crate::{combat, diplomacy, economy, lifecycle, movement, progression};
use c6_core::PlayerId;
use c6_state::{Phase, ProductionItem, ProductionOrder};

impl Simulator {
    pub(super) fn prepare(&self, actor: PlayerId, command: &Command) -> Result<Plan, CommandError> {
        if self.state.phase() == Phase::Finished || self.state.victory().is_some() {
            return Err(CommandError::GameFinished);
        }
        if self.state.active_player() != actor {
            return Err(CommandError::NotActivePlayer);
        }
        let player = self
            .state
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        if !player.alive {
            return Err(CommandError::PlayerEliminated);
        }

        if !matches!(command, Command::Vote(_))
            && let Some(issue) = self.state.congress().pending(actor).next()
        {
            return Err(CommandError::PendingObligation(Obligation::Vote(issue)));
        }
        if let Some(capture) = self.state.pending_capture()
            && !matches!(command, Command::ResolveCapture { .. })
        {
            return Err(CommandError::PendingObligation(Obligation::ResolveCapture(
                capture.city,
            )));
        }
        match command {
            Command::DeliverScoutReport { scout } => {
                crate::world::barbarians::raids::delivery(&self.state, actor, *scout)
                    .map(Plan::DeliverScoutReport)
                    .ok_or_else(|| CommandError::Rule("scout cannot report here".into()))
            }
            Command::AdvanceExpedition { tribe } => {
                let mut queries =
                    movement::SpatialQueries::new(&self.rules, &self.state, &self.runtime, actor);
                queries
                    .expedition_advance(*tribe)
                    .map(|progress| Plan::AdvanceExpedition(*tribe, progress))
                    .ok_or_else(|| CommandError::Rule("force has not reached its objective".into()))
            }
            Command::ReturnRaid { tribe } => {
                if self
                    .state
                    .tribes()
                    .get(tribe.index())
                    .is_some_and(|t| t.raid_return_due(self.state.turn()))
                    && crate::world::barbarians::raids::rallied(&self.state, actor, *tribe)
                {
                    Ok(Plan::ReturnRaid(*tribe))
                } else {
                    Err(CommandError::Rule("raid force has not returned".into()))
                }
            }
            Command::MusterRaid { tribe, recruits } => crate::world::barbarians::raids::deficits(
                &self.rules,
                &self.state,
                actor,
                *tribe,
                recruits,
            )
            .map(|needed| {
                Plan::MusterRaid(
                    *tribe,
                    needed,
                    if needed == [0; 4] {
                        recruits.clone()
                    } else {
                        Vec::new()
                    },
                )
            })
            .ok_or_else(|| CommandError::Rule("invalid raid recruitment".into())),
            Command::Escort { guard, charge } => {
                if !movement::can_escort(&self.rules, &self.state, actor, *guard, *charge) {
                    return Err(movement::MoveError::InvalidEscort.into());
                }
                Ok(Plan::Escort(*guard, Some(*charge)))
            }
            Command::BreakEscort { unit } => {
                if !self
                    .state
                    .units()
                    .get(*unit)
                    .is_some_and(|u| u.owner == actor && u.escort.is_some())
                {
                    return Err(movement::MoveError::InvalidEscort.into());
                }
                Ok(Plan::Escort(*unit, None))
            }
            Command::MergeUnits {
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
            Command::ActivateGreatPerson { unit } => progression::great_people::actions::prepare(
                self.stock_ids,
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
            )
            .map(Plan::ActivateGreatPerson)
            .ok_or_else(|| CommandError::Rule("cannot activate Great Person".into())),
            Command::GreatPerson(order) => {
                progression::great_people::validate(&self.rules, &self.state, actor, *order)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::GreatPerson(*order))
            }
            Command::ChooseDedication { dedication } => {
                if !progression::ages::available(player, self.state.world_era())
                    .any(|d| d == *dedication)
                {
                    return Err(CommandError::Rule("dedication unavailable".into()));
                }
                Ok(Plan::ChooseDedication(*dedication))
            }
            Command::SwapUnits { first, second } => Ok(Plan::Swap(movement::prepare_swap(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *first,
                *second,
            )?)),
            Command::RepairRoute { unit } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .filter(|u| {
                        u.owner == actor
                            && u.charges > 0
                            && !self.rules.unit(u.kind).great_person
                            && !u.movement.is_zero()
                            && self.state.board().is_route_pillaged(u.plot)
                    })
                    .ok_or_else(|| CommandError::Rule("cannot repair route".into()))?;
                Ok(Plan::RepairRoute(*unit, u.plot))
            }
            Command::BuilderAction { builder, action } => economy::actions::prepare_builder_action(
                &self.rules,
                &self.state,
                actor,
                *builder,
                *action,
            )
            .map(Plan::BuilderAction)
            .map_err(|m| CommandError::Rule(m.into())),
            Command::ResolveCapture { city, disposition } => {
                lifecycle::ownership::validate_disposition(&self.state, actor, *city, *disposition)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::ResolveCapture(*city, *disposition))
            }
            Command::BuildTunnel { engineer, mountain } => {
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
            Command::CrossTunnel { unit, to } => {
                Ok(Plan::Move(movement::infrastructure::crossing(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    actor,
                    *unit,
                    *to,
                )?))
            }
            Command::TransferToCity { unit, to } => {
                Ok(Plan::Transfer(movement::transfer::prepare(
                    &self.rules,
                    &self.state,
                    &self.runtime,
                    actor,
                    *unit,
                    *to,
                )?))
            }
            Command::MoveUnit { unit, to } => Ok(Plan::Move(movement::prepare_step(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
                *to,
            )?)),
            Command::MoveTo { unit, destination }
            | Command::MoveVia {
                unit, destination, ..
            } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor {
                    return Err(CommandError::Rule("unit not owned".into()));
                }
                if self.rules.unit(u.kind).flags.is_trader
                    && economy::trade::is_active_trader(&self.state, *unit)
                {
                    return Err(CommandError::Rule("trader is on an active route".into()));
                }
                if self.rules.unit(u.kind).domain == c6_rules::Domain::Air {
                    return Err(CommandError::Rule("aircraft must rebase".into()));
                }
                if destination.index() >= self.state.board().plot_count() {
                    return Err(CommandError::Rule("invalid plot".into()));
                }
                let mut steps = Vec::new();
                if let Command::MoveVia { via, .. } = command {
                    let g = self.state.board().geometry();
                    if via.len() >= g.plot_count() {
                        return Err(CommandError::Rule("route too long".into()));
                    }
                    let mut from = u.plot;
                    for &plot in via.iter().chain(std::iter::once(destination)) {
                        if plot.index() >= g.plot_count() || plot == from {
                            return Err(CommandError::Rule("invalid waypoint".into()));
                        }
                        steps.push(c6_state::game::Waypoint {
                            plot,
                            turn: self.state.turn(),
                            tunnel: !g.is_adjacent(from, plot),
                        });
                        from = plot;
                    }
                    steps.reverse();
                }
                Ok(Plan::MoveTo {
                    steps,
                    unit: *unit,
                    destination: *destination,
                })
            }
            Command::Attack {
                attacker,
                mode,
                plot,
            } => Ok(Plan::Attack(combat::prepare_unit_attack(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *attacker,
                *mode,
                *plot,
            )?)),
            Command::CityStrike { city, target } => Ok(Plan::Strike(strikes::prepare(
                &self.rules,
                &self.state,
                actor,
                Site::City(*city),
                *target,
            )?)),
            Command::DistrictStrike { district, target } => Ok(Plan::Strike(strikes::prepare(
                &self.rules,
                &self.state,
                actor,
                Site::District(*district),
                *target,
            )?)),
            Command::FoundCity { settler, name } => {
                let plot = lifecycle::can_found_city(&self.rules, &self.state, actor, *settler)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundCity {
                    settler: *settler,
                    plot,
                    name: name.clone(),
                })
            }
            Command::ImproveTile {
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
            Command::FortifyUnit { unit } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor || u.movement.is_zero() || !self.rules.unit(u.kind).is_combat()
                {
                    return Err(CommandError::Rule("unit cannot fortify".into()));
                }
                Ok(Plan::Fortify(*unit))
            }
            Command::SkipUnit { unit } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor {
                    return Err(CommandError::Rule("unit not owned".into()));
                }
                Ok(Plan::Skip(*unit))
            }
            Command::NameBand { unit, name } => {
                if !progression::concerts::can_name(&self.rules, &self.state, actor, *unit)
                    || name.trim().is_empty()
                {
                    return Err(CommandError::Rule("cannot name this band".into()));
                }
                Ok(Plan::NameBand(*unit, name.clone()))
            }
            Command::PerformConcert { unit } => {
                progression::concerts::prepare(&self.rules, &self.state, actor, *unit)
                    .map(Plan::PerformConcert)
                    .ok_or_else(|| CommandError::Rule("concert unavailable".into()))
            }
            Command::PromoteUnit { unit, promotion } => {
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
            Command::UpgradeUnit { unit } => {
                let up = economy::actions::prepare_upgrade(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Upgrade(up))
            }
            Command::CondemnHeretic { unit } | Command::PlunderTradeRoute { unit } => {
                use combat::occupation::Action;
                let action = if matches!(command, Command::CondemnHeretic { .. }) {
                    Action::Condemn
                } else {
                    Action::Plunder
                };
                action
                    .validate(&self.rules, &self.state, &self.runtime, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Occupation(*unit, action))
            }
            Command::ExtractArtifact { unit } => {
                crate::progression::archaeology::extractable(&self.rules, &self.state, actor, *unit)
                    .map(|site| Plan::ExtractArtifact(*unit, site))
                    .ok_or_else(|| CommandError::Rule("cannot excavate this site".into()))
            }
            Command::ChooseArtifactPlayer { player } => {
                crate::progression::archaeology::choices(&self.state, actor)
                    .any(|id| id == *player)
                    .then_some(Plan::ChooseArtifactPlayer(*player))
                    .ok_or_else(|| CommandError::Rule("invalid artifact origin".into()))
            }
            Command::CoastalRaid { unit, plot } => economy::coastal_raid::prepare(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
                *plot,
            )
            .map(Plan::CoastalRaid)
            .ok_or_else(|| CommandError::Rule("cannot raid this plot".into())),
            Command::Pillage { unit } => {
                let pp = economy::actions::prepare_pillage(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Pillage(pp))
            }
            Command::EstablishTradeRoute {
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
            Command::LaunchInquisition { apostle } => {
                progression::religion::inquisition_cost(&self.rules, &self.state, actor, *apostle)
                    .map(|n| Plan::LaunchInquisition(*apostle, n))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            Command::RemoveHeresy { inquisitor } => {
                let (city, religion) = progression::religion::spread_target(
                    &self.rules,
                    &self.state,
                    actor,
                    *inquisitor,
                    true,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SpreadReligion {
                    unit: *inquisitor,
                    city,
                    religion,
                })
            }
            Command::EvangelizeBelief { apostle, belief } => progression::religion::can_evangelize(
                &self.rules,
                &self.state,
                actor,
                *apostle,
                *belief,
            )
            .map(|r| Plan::Evangelize(*apostle, *belief, r))
            .map_err(|m| CommandError::Rule(m.into())),
            Command::FoundPantheon { belief } => {
                progression::religion::can_found_pantheon(&self.rules, &self.state, actor, *belief)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundPantheon(*belief))
            }
            Command::FoundReligion {
                prophet,
                founder_belief,
                follower_belief,
            } => {
                let holy_city = progression::religion::can_found_religion(
                    &self.rules,
                    &self.state,
                    actor,
                    *prophet,
                    *founder_belief,
                    *follower_belief,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundReligion {
                    prophet: *prophet,
                    holy_city,
                    founder_belief: *founder_belief,
                    follower_belief: *follower_belief,
                })
            }
            Command::PurchaseBuildingFaith { city, building } => {
                let cost = progression::religion::benefits::building_cost(
                    &self.rules,
                    &self.state,
                    actor,
                    *city,
                    *building,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                if player.faith < cost {
                    return Err(CommandError::Rule("insufficient faith".into()));
                }
                Ok(Plan::PurchaseBuildingFaith {
                    city: *city,
                    building: *building,
                    cost,
                })
            }
            Command::PurchaseFaith { city, unit } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                let cost =
                    economy::faith_purchase_cost_hundredths(&self.rules, &self.state, *city, *unit)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                if player.faith < cost {
                    return Err(CommandError::Rule("insufficient faith".into()));
                }
                Ok(Plan::PurchaseFaith {
                    city: *city,
                    unit: *unit,
                    cost,
                })
            }
            Command::SpreadReligion { unit } => {
                let (city, religion) = progression::religion::can_spread_religion(
                    &self.rules,
                    &self.state,
                    actor,
                    *unit,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SpreadReligion {
                    unit: *unit,
                    city,
                    religion,
                })
            }
            Command::PromoteGovernor { promotion } => {
                if !player.can_promote_governor(*promotion) {
                    return Err(CommandError::Rule("governor promotion unavailable".into()));
                }
                Ok(Plan::PromoteGovernor {
                    promotion: *promotion,
                })
            }
            Command::AssignGovernor { governor, city } => {
                diplomacy::loyalty::can_assign_governor(&self.state, actor, *governor, *city)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::AssignGovernor {
                    governor: *governor,
                    city: *city,
                })
            }
            Command::MoveProduction { city, from, .. }
            | Command::CancelProduction { city, index: from } => {
                let to = if let Command::MoveProduction { to, .. } = command {
                    Some(*to)
                } else {
                    None
                };
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor
                    || *from >= c.queue.len()
                    || to.is_some_and(|i| i >= c.queue.len())
                {
                    return Err(CommandError::Rule("invalid production queue edit".into()));
                }
                if let Some(0) = to {
                    economy::can_produce(&self.rules, &self.state, *city, c.queue[*from].item)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                }
                Ok(Plan::EditQueue {
                    city: *city,
                    from: *from,
                    to,
                })
            }
            Command::QueueProduction { city, item } | Command::SetProduction { city, item } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                economy::can_produce(&self.rules, &self.state, *city, *item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let cost =
                    economy::city_production_cost_hundredths(&self.rules, &self.state, c, *item);
                let append = matches!(command, Command::QueueProduction { .. });
                if !matches!(item, ProductionItem::Unit(_) | ProductionItem::Project(_))
                    && c.queue
                        .iter()
                        .skip(usize::from(!append))
                        .any(|o| match (o.item, *item) {
                            (
                                ProductionItem::Wonder { kind: a, .. },
                                ProductionItem::Wonder { kind: b, .. },
                            ) => a == b,
                            _ => o.item == *item,
                        })
                {
                    return Err(CommandError::Rule("already queued".into()));
                }
                Ok(Plan::SetProduction {
                    city: *city,
                    append,
                    order: ProductionOrder {
                        item: *item,
                        progress: 0,
                        fraction: 0,
                        cost,
                    },
                })
            }
            Command::PurchasePlot { city, plot } => {
                let cost =
                    economy::plot_purchase_cost(&self.rules, &self.state, actor, *city, *plot)
                        .ok_or_else(|| CommandError::Rule("plot cannot be purchased".into()))?;
                if player.gold < cost {
                    return Err(CommandError::Rule("insufficient gold".into()));
                }
                Ok(Plan::PurchasePlot {
                    city: *city,
                    plot: *plot,
                    cost,
                })
            }
            Command::PurchaseGold { city, item } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                economy::can_produce(&self.rules, &self.state, *city, *item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let cost =
                    economy::gold_purchase_cost_hundredths(&self.rules, &self.state, *city, *item)
                        .ok_or_else(|| {
                            CommandError::Rule("item cannot be purchased with gold".into())
                        })?;
                if player.gold < cost {
                    return Err(CommandError::Rule("insufficient gold".into()));
                }
                Ok(Plan::PurchaseGold {
                    city: *city,
                    item: *item,
                    cost,
                })
            }
            Command::SetCitizenFocus { city, focus } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                Ok(Plan::SetCitizenFocus {
                    city: *city,
                    focus: *focus,
                })
            }
            Command::ChooseTech { tech } => {
                if !progression::can_research_tech(&self.rules, &self.state, actor, *tech) {
                    return Err(CommandError::Rule("tech unavailable".into()));
                }
                Ok(Plan::ChooseTech(*tech))
            }
            Command::ChooseCivic { civic } => {
                if !progression::can_research_civic(&self.rules, &self.state, actor, *civic) {
                    return Err(CommandError::Rule("civic unavailable".into()));
                }
                Ok(Plan::ChooseCivic(*civic))
            }
            Command::SetGovernment { government } => {
                progression::can_adopt_government(&self.rules, &self.state, actor, *government)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SetGovernment(*government))
            }
            Command::SetPolicies { policies } => {
                progression::validate_policies(&self.rules, &self.state, actor, policies)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SetPolicies(policies.clone()))
            }
            Command::Launch(strike) => {
                combat::weapons::validate(
                    &self.rules,
                    self.stock_ids,
                    &self.state,
                    &self.runtime,
                    actor,
                    *strike,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Launch(*strike))
            }
            Command::Jump { unit, to } => {
                movement::prepare_jump(&self.rules, &self.state, &self.runtime, actor, *unit, *to)
                    .map(Plan::Jump)
                    .map_err(|m| CommandError::Move(m.into()))
            }
            Command::Air(order) => combat::air::prepare(&self.rules, &self.state, actor, *order)
                .map(Plan::Air)
                .map_err(|m| CommandError::Rule(m.into())),
            Command::Espionage(order) => {
                crate::espionage::validate(&self.rules, &self.state, actor, *order)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Espionage(*order))
            }
            Command::CreatePark { naturalist, north } => {
                progression::parks::prepare(&self.rules, &self.state, actor, *naturalist, *north)
                    .map(|site| Plan::CreatePark(*naturalist, site))
                    .ok_or_else(|| CommandError::Rule("invalid park".into()))
            }
            Command::GreatWork(order) => {
                progression::works::validate(&self.rules, &self.state, actor, *order)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::GreatWork(*order))
            }
            Command::Vote(vote) => {
                diplomacy::congress::validate_with_rules(&self.rules, &self.state, actor, *vote)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Vote(*vote))
            }
            Command::Deal(order) => diplomacy::deals::prepare(
                &self.rules,
                self.stock_ids,
                &self.state,
                actor,
                order.clone(),
            )
            .map(Plan::Deal)
            .map_err(|m| CommandError::Rule(m.into())),
            Command::DeclareWar { target } | Command::DeclareWarWithCause { target, .. } => {
                let requested = if let Command::DeclareWarWithCause { cause, .. } = command {
                    Some(*cause)
                } else {
                    None
                };
                diplomacy::casus::select(
                    &self.rules,
                    self.stock_ids,
                    &self.state,
                    actor,
                    *target,
                    requested,
                )
                .map(|cause| Plan::DeclareWar(*target, cause))
                .map_err(|m| CommandError::Rule(m.into()))
            }
            Command::Denounce { target } => {
                diplomacy::statements::can_denounce(&self.state, actor, *target)
                    .then_some(Plan::Denounce(*target))
                    .ok_or_else(|| CommandError::Rule("cannot denounce".into()))
            }
            Command::RequestPromise { target, kind } => {
                diplomacy::statements::can_request_kind(&self.state, actor, *target, *kind)
                    .then_some(Plan::RequestPromise(*target, *kind))
                    .ok_or_else(|| CommandError::Rule("cannot request promise".into()))
            }
            Command::AnswerPromise {
                requester,
                kind,
                accept,
            } => diplomacy::statements::can_answer_kind(&self.state, actor, *requester, *kind)
                .then_some(Plan::AnswerPromise(*requester, *kind, *accept))
                .ok_or_else(|| CommandError::Rule("no promise request".into())),
            Command::RequestConversionPromise { target } => {
                diplomacy::statements::can_request(&self.state, actor, *target)
                    .then_some(Plan::RequestPromise(
                        *target,
                        c6_state::diplomacy::PromiseKind::Conversion,
                    ))
                    .ok_or_else(|| CommandError::Rule("cannot request promise".into()))
            }
            Command::AnswerConversionPromise { requester, accept } => {
                diplomacy::statements::can_answer(&self.state, actor, *requester)
                    .then_some(Plan::AnswerPromise(
                        *requester,
                        c6_state::diplomacy::PromiseKind::Conversion,
                        *accept,
                    ))
                    .ok_or_else(|| CommandError::Rule("no conversion request".into()))
            }
            Command::MakePeace { target } => {
                diplomacy::can_make_peace(&self.state, actor, *target)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::MakePeace(*target))
            }
            Command::Levy { city_state } => {
                let cost = diplomacy::levy::cost(&self.rules, &self.state, actor, *city_state)
                    .ok_or_else(|| CommandError::Rule("levy unavailable".into()))?;
                if player.gold < cost {
                    return Err(CommandError::Rule("insufficient gold".into()));
                }
                Ok(Plan::Levy(*city_state, cost))
            }
            Command::SendEnvoy { city_state } => {
                diplomacy::can_send_envoy(&self.state, actor, *city_state)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SendEnvoy(*city_state))
            }
            Command::EndTurn => {
                if let Some(ob) = self.iter_obligations(actor).next() {
                    return Err(CommandError::PendingObligation(ob));
                }
                Ok(Plan::EndTurn)
            }
        }
    }
}
