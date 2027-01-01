//! Command-only campaign on the README map. Both capitals settle in place.
//! The route is a scenario objective, even before the expedition reveals China.
use c6_ai::{HeuristicPolicy, MatchSnapshot, NpcDriver, Policy};
use c6_core::{BuildingKind, CivicKind, TechKind, UnitKind};
use c6_core::{PlayerId, PlotId, Rng, UnitId};
use c6_rules::{AttackMode, Leader};
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use c6_sim::state::{Phase, PlayerKind, ProductionItem, VictoryKind};
use c6_sim::{
    CaptureDisposition, CityOrder, CombatOrder, Command, DiplomacyOrder, MatchConfig,
    MovementOrder, Obligation, ProgressionOrder, Simulator, UnitOrder, combat::CombatTarget,
};
use c6_view::PlayerView;

#[path = "campaign/finish.rs"]
mod finish;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);

fn issue(sim: &mut Simulator, cmd: Command) {
    let s = sim.state();
    let actor = s.active_player();
    let t = s.turn();

    sim.execute(actor, cmd.clone())
        .unwrap_or_else(|e| panic!("{t} {actor:?} {cmd:?} {e:?}"))
}

fn view(sim: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, sim.state().active_player()).unwrap()
}

// Rome trains an expeditionary force. Qin builds up the capital and pursues
// science. Use the standard driver for other prompts such as dedications.
fn prepare(sim: &mut Simulator, rng: &mut Rng, fortified: bool) {
    let mut policy = HeuristicPolicy::new();
    loop {
        let v = view(sim);
        let rome = v.actor() == ROME;
        let cmd = if v.player().capital.is_none() {
            let settler = v
                .owned_units()
                .find(|(_, u)| u.kind == UnitKind::Settler)
                .unwrap()
                .0;
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: if rome { "Rome" } else { "Chang'an" }.into(),
            })
        } else if let Some(o) = v.iter_obligations().next() {
            match o {
                Obligation::AnswerFirstMeeting(sender) => {
                    let meeting = sim
                        .state()
                        .diplomacy()
                        .first_meetings()
                        .iter()
                        .find(|m| m.computer == sender && m.human == v.actor())
                        .unwrap();
                    Command::Diplomacy(DiplomacyOrder::AnswerFirstMeeting {
                        sender,
                        stage: meeting.stage,
                        positive: false,
                    })
                }
                Obligation::ChooseTech => {
                    let path: &[_] = if fortified {
                        &[
                            TechKind::Mining,
                            TechKind::Masonry,
                            TechKind::AnimalHusbandry,
                            TechKind::Archery,
                        ]
                    } else if rome {
                        &[TechKind::AnimalHusbandry, TechKind::Archery]
                    } else {
                        &[TechKind::Pottery, TechKind::Writing]
                    };
                    let tech = v
                        .iter_available_techs()
                        .min_by_key(|t| path.iter().position(|x| x == t).unwrap_or(path.len()))
                        .unwrap();
                    Command::Progression(ProgressionOrder::ChooseTech { tech })
                }
                Obligation::ChooseCivic => {
                    let civic = v
                        .iter_available_civics()
                        .min_by_key(|&c| {
                            [CivicKind::Craftsmanship, CivicKind::MilitaryTradition]
                                .iter()
                                .position(|&x| x == c)
                                .unwrap_or(2)
                        })
                        .unwrap();
                    Command::Progression(ProgressionOrder::ChooseCivic { civic })
                }
                Obligation::ChooseProduction(city) => {
                    let items = v.iter_producible_items(city).collect::<Vec<_>>();
                    let archers = v
                        .owned_units()
                        .filter(|(_, u)| u.kind == UnitKind::Archer)
                        .count();
                    let item = if fortified
                        && !rome
                        && items.contains(&ProductionItem::Building(BuildingKind::AncientWalls))
                    {
                        ProductionItem::Building(BuildingKind::AncientWalls)
                    } else if fortified
                        && rome
                        && items.contains(&ProductionItem::Unit(UnitKind::BatteringRam))
                        && !v
                            .owned_units()
                            .any(|(_, u)| u.kind == UnitKind::BatteringRam)
                    {
                        ProductionItem::Unit(UnitKind::BatteringRam)
                    } else if rome {
                        if archers < 3
                            && v.owned_units()
                                .filter(|(_, u)| u.kind == UnitKind::Warrior)
                                .count()
                                >= 5
                            && items.contains(&ProductionItem::Unit(UnitKind::Archer))
                        {
                            ProductionItem::Unit(UnitKind::Archer)
                        } else {
                            ProductionItem::Unit(UnitKind::Warrior)
                        }
                    } else {
                        items
                            .into_iter()
                            .min_by_key(|&i| match i {
                                ProductionItem::Building(_) => 0,
                                ProductionItem::District { kind, .. }
                                    if kind == c6_core::DistrictKind::Campus =>
                                {
                                    1
                                }
                                ProductionItem::Project(_) => 2,
                                ProductionItem::Wonder { .. } => 3,
                                ProductionItem::Unit(k) if k == UnitKind::Builder => 4,
                                _ => 5,
                            })
                            .unwrap()
                    };
                    Command::City(CityOrder::Produce {
                        placement: c6_sim::state::QueuePlacement::Replace(0),
                        city,
                        item,
                    })
                }
                _ => policy.choose_command(&v, rng),
            }
        } else {
            break;
        };
        issue(sim, cmd);
    }
}

fn strike(sim: &mut Simulator, unit: UnitId, a: c6_view::AttackOption) {
    let plot = a.target_plot;
    let v = view(sim);
    assert!(v.can_attack(unit, a.mode, plot));
    let city = if let CombatTarget::City(id) = a.target {
        let siege = v.visible_siege(plot).unwrap();
        let district = sim.state().board().district(plot).unwrap();
        let defender = PlayerView::from_simulator(sim, QIN).unwrap();
        assert_eq!(
            defender
                .own_district(district)
                .map(|_| c6_sim::combat::besieged(sim.state(), district)),
            Some(siege)
        );
        assert!(
            v.visible_city_defenses(id)
                .any(|(p, strength, _)| p == plot && strength > 0)
        );
        assert!(a.forecast.defender_strength > 0);
        if a.forecast.defender_damage <= 0 {
            // A simultaneous lethal exchange can spare the garrison at
            // one HP, even when earlier arrows already reduced it to zero.
            assert_eq!(a.mode, AttackMode::Melee);
            assert!(a.forecast.attacker_damage >= i32::from(v.own_unit(unit).unwrap().hp));
            assert_eq!(a.forecast.defender_damage, i32::from(a.target_hp) - 1);
        }
        assert_eq!(a.forecast.attacker_damage > 0, a.mode == AttackMode::Melee);
        let c = sim.state().cities().get(id).unwrap();
        let before = (id, c.outer_hp, c.outer_max_hp, c.population);
        assert_eq!(
            v.projected_attack(unit, a.mode, plot).unwrap().forecast,
            a.forecast
        );
        Some(before)
    } else {
        None
    };
    issue(
        sim,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: a.mode,
            plot,
        }),
    );
    if let Some((id, outer, outer_max, population)) = city {
        let s = sim.state();
        let c = s.cities().get(id).unwrap();
        if c.owner == ROME {
            assert!(s.congress().emergencies.is_empty());
            assert_eq!(a.mode, AttackMode::Melee);

            assert_eq!(c.owner, ROME);
            assert_eq!(c.original_owner, QIN);
            assert_eq!(c.population, (population * 75 / 100).max(1));
            assert_eq!(c.hp, c.max_hp / 2);
            let walls = if outer_max > 0 { 100 } else { 0 };
            assert_eq!((c.outer_hp, c.outer_max_hp), (walls, walls));
            assert_eq!(c.has_building(BuildingKind::AncientWalls), walls > 0);
            assert_eq!(s.units().get(unit).unwrap().plot, plot);
            assert_eq!(s.pending_capture().unwrap().city, id);
            assert_eq!(s.pending_victory().unwrap().kind, VictoryKind::Domination);
            assert!(s.victory().is_none());
            assert_eq!(
                [
                    CaptureDisposition::Keep,
                    CaptureDisposition::Raze,
                    CaptureDisposition::Liberate,
                    CaptureDisposition::LiberatePrevious,
                    CaptureDisposition::Reject
                ]
                .into_iter()
                .filter(|&x| c6_sim::lifecycle::ownership::validate_disposition(
                    sim.state(),
                    sim.state().active_player(),
                    id,
                    x
                )
                .is_ok())
                .collect::<Vec<_>>(),
                // Raw conquest directives bypass the UI's razing and liberation filters.
                [
                    CaptureDisposition::Keep,
                    CaptureDisposition::Raze,
                    CaptureDisposition::Liberate,
                    CaptureDisposition::LiberatePrevious
                ]
            );
            let turn = s.turn();
            finish::replay(
                sim,
                Command::City(CityOrder::ResolveCapture {
                    city: id,
                    disposition: CaptureDisposition::Keep,
                }),
            );
            finish::check(sim, ROME, VictoryKind::Domination, turn, None);
        } else {
            assert!(c.hp <= a.target_hp && c.outer_hp <= outer);
            if let Some(u) = s.units().get(unit) {
                assert_ne!(u.plot, plot);
            }
            assert_eq!(c.owner, QIN);
        }
    }
}

fn march(sim: &mut Simulator, unit: UnitId, target: PlotId, hold_fire: bool) {
    let v = view(sim);
    let Some(u) = v.own_unit(unit) else { return };
    if !(u.kind == UnitKind::Warrior
        || u.kind == UnitKind::Archer
        || u.kind == UnitKind::BatteringRam)
        || u.movement.is_zero()
    {
        return;
    }
    let d = v.distance(u.plot, target);

    let promotion = v.iter_legal_promotions(unit).next();
    if let Some(promotion) = promotion {
        issue(
            sim,
            Command::Unit(UnitOrder::PromoteUnit { unit, promotion }),
        );
        return;
    }
    // Keep the cordon intact while wounded warriors recover. Commit to
    // melee when the ram arrives or the cordon cuts off garrison healing.
    let siege = v.visible_siege(target) == Some(true)
        || v.owned_units()
            .any(|(_, u)| u.kind == UnitKind::BatteringRam && v.distance(u.plot, target) == 1);
    // Reserve the final assault for the ram once it reaches the assembly area.
    let rally = v.assault_site(target).is_some_and(|s| s.armed)
        && v.owned_units().any(|(_, u)| {
            u.kind == UnitKind::BatteringRam && (2..=6).contains(&v.distance(u.plot, target))
        });
    if let Some(a) = v
        .iter_legal_attacks(unit)
        .filter(|a| !(rally || hold_fire) || a.target_plot != target)
        .filter(|a| {
            a.target_plot != target && (d > 1 || v.assault_site(target).is_some_and(|s| s.armed))
                || a.mode == AttackMode::Ranged
                || siege && (u.hp > 50 || a.target_hp < 25)
        })
        .min_by_key(|a| (a.target_plot != target, a.target_hp))
    {
        strike(sim, unit, a);
        return;
    }
    if d <= 1 || u.hp < 55 {
        return;
    }
    // Cross the isthmus westward, then rally east of the objective. Leave
    // route selection and any interrupts to the ordinary MoveTo operation.
    let g = sim.state().board().geometry();
    let approach = if u.kind == UnitKind::BatteringRam {
        12
    } else {
        6
    };
    if d > approach {
        let destination = if g.coord(u.plot).x > 25 {
            g.plot_at(22, 12).unwrap()
        } else {
            g.plot_at(13, 12).unwrap()
        };
        issue(
            sim,
            Command::Movement(MovementOrder::MoveTo { unit, destination }),
        );
        return;
    }
    let mut q = v.spatial_queries(Default::default());
    let mut goals = v.neighbors(target).to_vec();
    if u.kind == UnitKind::Archer {
        goals = goals
            .iter()
            .flat_map(|&p| v.neighbors(p))
            .filter(|&p| v.distance(p, target) == 2 && p != u.plot)
            .collect();
    }
    goals.sort_by_key(|&p| v.distance(u.plot, p));
    if !v.is_at_war(QIN) {
        goals.insert(0, target);
    }
    for destination in goals {
        if q.ordered(unit, destination, MovePolicy::explore(false, false))
            .is_some()
        {
            issue(
                sim,
                Command::Movement(MovementOrder::MoveTo { unit, destination }),
            );
            return;
        }
    }
}

fn invade(sim: &mut Simulator, target: PlotId, hold_fire: bool) {
    if view(sim).can_declare_war(QIN) {
        issue(
            sim,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: QIN }),
        );
    }
    let v = view(sim);
    let city = v.player().capital;
    let item = ProductionItem::Unit(UnitKind::Warrior);
    if v.purchase_cost(city, item, c6_sim::economy::Currency::Gold)
        .is_some_and(|g| v.player().gold >= g)
    {
        issue(
            sim,
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city,
                item,
            }),
        );
    }
    let v = view(sim);
    let mut army = v
        .owned_units()
        .map(|(id, u)| ((u.kind != UnitKind::Archer, v.distance(u.plot, target)), id))
        .collect::<Vec<_>>();
    army.sort_by_key(|x| x.0);
    for (_, id) in army {
        march(sim, id, target, hold_fire);
        if sim.state().victory().is_some() {
            break;
        }
    }
}

fn garrison(sim: &mut Simulator) {
    let v = view(sim);
    let city = v.owned_cities().next().unwrap().1;
    let garrison = v
        .owned_units()
        .find(|(_, u)| u.kind == UnitKind::Warrior && v.can_step(u.id, city.plot))
        .map(|p| p.0);
    let to = city.plot;
    if let Some(unit) = garrison {
        issue(sim, Command::Movement(MovementOrder::MoveUnit { unit, to }));
    }
}

#[derive(Default)]
struct Siege {
    shots: u32,
    ordered: bool,
    damaged: bool,
    repaired: bool,
    ram: bool,
    breached: bool,
}

impl Siege {
    fn defend(&mut self, sim: &mut Simulator) {
        let v = view(sim);
        let city = v.player().capital;
        let c = sim.state().cities().get(city).unwrap();
        self.damaged |= c.outer_hp < c.outer_max_hp;
        if self.ordered && c.outer_hp == c.outer_max_hp {
            self.repaired = true;
        }
        if !self.repaired && c.outer_hp < c.outer_max_hp {
            let repair = v.iter_producible_items(city).find(|&item| {
                matches!(item, ProductionItem::Project(k) if v.rules().project(k).repair_outer_defenses)
            });
            if let Some(item) = repair {
                self.ordered = true;
                if c.active_order().is_none_or(|o| o.item != item) {
                    issue(
                        sim,
                        Command::City(CityOrder::Produce {
                            placement: c6_sim::state::QueuePlacement::Replace(0),
                            city,
                            item,
                        }),
                    );
                }
            }
        }
        let v = view(sim);
        let c = v.own_city(city).unwrap();
        self.breached |= c.outer_max_hp > 0 && c.outer_hp == 0;
        if c.outer_hp > 0 {
            self.ram |= sim.state().units().iter().any(|(_, u)| {
                u.owner == ROME
                    && u.kind == UnitKind::BatteringRam
                    && v.distance(u.plot, c.plot) == 1
            });
        }
        let shot = v
            .iter_site_strikes(StrikeSite::City(city))
            .min_by_key(|&id| {
                let u = sim.state().units().get(id).unwrap();
                // Clear raiders first so they cannot reset the repair timer.
                (u.owner == ROME, u.hp)
            });
        if let Some(target) = shot {
            let site = StrikeSite::City(city);
            assert!(c.has_building(BuildingKind::AncientWalls) && c.outer_hp > 0);
            assert!(v.forecast_strike(site, target).is_some());
            let hp = sim.state().units().get(target).unwrap().hp;
            issue(
                sim,
                Command::Combat(CombatOrder::Strike(StrikeSite::City(city), target)),
            );
            let remaining = sim
                .state()
                .units()
                .get(target)
                .map_or(0, |u| i32::from(u.hp));
            assert!(remaining < i32::from(hp));
            assert!(
                view(sim)
                    .iter_site_strikes(StrikeSite::City(city))
                    .next()
                    .is_none()
            );
            self.shots += 1;
        }
    }
}

#[test]
fn trajan_conquers_qin_from_the_default_duel_opening() {
    campaign(false)
}
#[test]
fn fortified_capital() {
    campaign(true)
}
fn campaign(fortified: bool) {
    let mut sim = Simulator::new_stock(MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            seats: &[c6_sim::SeatDifficulty {
                human: true,
                difficulty: None,
            }],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut npc = NpcDriver::new();
    let mut rng = sim.state().rng().policy;
    let target = sim
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.owner == QIN && u.kind == UnitKind::Settler)
        .unwrap()
        .1
        .plot;
    let mut resumed = false;
    let mut siege = Siege::default();
    while sim.state().turn() <= sim.state().turn_limit() && sim.state().victory().is_none() {
        let v = view(&sim);
        let actor = v.actor();
        if v.player().kind != PlayerKind::Major {
            sim.execute_decision(actor, npc.decide(&sim)).unwrap();
            continue;
        }
        npc.observe_major(&v);
        prepare(&mut sim, &mut rng, fortified);
        if actor == QIN {
            garrison(&mut sim);
            if fortified {
                siege.defend(&mut sim);
                prepare(&mut sim, &mut rng, fortified);
            }
            npc.finish_major(&view(&sim));
            issue(&mut sim, Command::EndTurn);
            continue;
        }
        // Let Qin fire twice before bombarding the walls, then pause for
        // repairs while Rome fights other units and brings up the ram.
        let hold_fire = fortified
            && (siege.shots < 2
                || !siege.repaired && siege.damaged
                || siege.repaired && !siege.ram);
        invade(&mut sim, target, hold_fire);
        if sim.state().victory().is_some() {
            break;
        }
        // Combat and movement can complete the currently selected civic or technology.
        prepare(&mut sim, &mut rng, fortified);
        npc.finish_major(&view(&sim));
        let s = sim.state();
        let capital = s.players().get(QIN).unwrap().original_capital;
        if !resumed
            && view(&sim).visible_siege(target) == Some(true)
            && let Some(c) = s.cities().get(capital)
            && c.hp < c.max_hp
        {
            let hp = c.hp;
            // Resume inside the siege, before China's healing check. Only the
            // state, NPC plans and policy stream survive this boundary.
            let save = MatchSnapshot {
                state: sim.snapshot(),
                npc_ai: npc.state().clone(),
                policy_rng: rng,
            };
            let bytes = bincode::serialize(&save).unwrap();
            let restored: MatchSnapshot = bincode::deserialize(&bytes).unwrap();
            assert!(save == restored);
            sim = Simulator::from_snapshot(restored.state);
            npc = NpcDriver::from_state(restored.npc_ai);
            rng = restored.policy_rng;
            issue(&mut sim, Command::EndTurn);
            assert_eq!(sim.state().active_player(), QIN);
            assert_eq!(sim.state().cities().get(capital).unwrap().hp, hp);
            resumed = true;
        } else {
            issue(&mut sim, Command::EndTurn);
        }
    }
    let s = sim.state();
    assert!(resumed);
    if fortified {
        assert!(siege.shots > 1);
        assert!(siege.repaired);
        assert!(siege.ram);
        assert!(siege.breached);
    }
    assert_eq!(s.phase(), Phase::Finished);
    let win = s.victory().unwrap();
    assert_eq!(
        (win.kind, win.winner, win.turn),
        (VictoryKind::Domination, ROME, s.turn())
    );
    assert!(s.pending_capture().is_none() && s.pending_victory().is_none());
    for p in [ROME, QIN] {
        let original = s.players().get(p).unwrap().original_capital;
        assert_eq!(s.cities().get(original).unwrap().owner, ROME);
    }
}
