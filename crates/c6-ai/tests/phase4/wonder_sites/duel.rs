//! Seed-one Duel. Stage research, sites and partial investments, then use commands.
use super::*;
use c6_core::{BuildingKind, CivicKind, TechKind, UnitKind, WonderKind};
use c6_core::{EntityId, ResourceKind, Yields};
use c6_rules::Leader;
use c6_sim::state::ProductionItem::Unit as Train;

const ROME: PlayerId = A;
const QIN: PlayerId = B;

fn checkpoint(s: &GameState) -> Simulator {
    let restored: GameState = bincode::deserialize(&bincode::serialize(s).unwrap()).unwrap();
    assert_eq!(&restored, s);
    Simulator::from_snapshot(restored)
}

fn stage<T>(sim: &mut Simulator, actor: PlayerId, f: impl FnOnce(&mut WorldMut<'_>) -> T) -> T {
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(actor);
    let result = f(&mut w);
    c6_sim::visibility::refresh_all(&mut w);
    *sim = checkpoint(&s);
    result
}

fn duel() -> (Simulator, CityId, CityId) {
    let mut sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let r = stock_rules();
    let [rome, china] = stage(&mut sim, ROME, |w| {
        [ROME, QIN].map(|owner| {
            let settler = w
                .state()
                .units()
                .iter()
                .find(|(_, u)| u.owner == owner && u.kind == UnitKind::Settler)
                .unwrap()
                .0;
            let plot = lifecycle::can_found_city(r, w.state(), owner, settler).unwrap();
            lifecycle::apply_found_city(w, owner, settler, plot, String::new())
        })
    });
    (sim, rome, china)
}

fn sites(s: &GameState, city: CityId) -> Vec<PlotId> {
    let c = s.cities().get(city).unwrap();
    c.territory
        .iter()
        .copied()
        .filter(|&p| {
            p != c.plot
                && s.board().natural_wonder(p).is_none()
                && !s.units().iter().any(|(_, u)| u.plot == p)
        })
        .collect()
}

fn terrain(w: &mut WorldMut<'_>, plot: PlotId, t: Terrain, hills: bool) {
    w.set_terrain(plot, t, hills);
    w.set_resource(plot, ResourceKind::NONE);
    w.set_feature(plot, Feature::None);
}

fn prepare(sim: &mut Simulator, city: CityId, plot: PlotId, k: WonderKind) -> ProductionItem {
    let owner = sim.state().cities().get(city).unwrap().owner;
    stage(sim, owner, |w| {
        unlock(w, owner, k);
        terrain(
            w,
            plot,
            if k == WonderKind::Pyramids || k == kind("petra") {
                Terrain::Desert
            } else {
                Terrain::Grassland
            },
            k == WonderKind::Oracle,
        );
    });
    let item = Wonder { kind: k, plot };
    let view = PlayerView::from_simulator(sim, owner).unwrap();
    assert!(
        view.own_city(city)
            .into_iter()
            .flat_map(|c| c6_sim::economy::wonder_plots(
                sim.rules(),
                sim.state(),
                c,
                view.player(),
                k
            ))
            .any(|p| p == plot)
    );
    assert_eq!(
        view.production_cost(city, item),
        Some(stock_rules().wonder(k).cost * 100)
    );
    assert_eq!(
        view.production_turns(city, item),
        view.income_and_production()
            .1
            .iter()
            .find(|f| f.city().id == city)
            .unwrap()
            .turns(item)
    );
    set(sim, city, item);
    item
}

fn queue(sim: &mut Simulator, city: CityId, item: ProductionItem) {
    sim.execute(
        sim.state().active_player(),
        Command::City(CityOrder::Produce {
            append: true,
            city,
            item,
        }),
    )
    .unwrap();
}

fn cancel(sim: &mut Simulator, city: CityId) {
    sim.execute(
        sim.state().active_player(),
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
}

fn replay(sim: &mut Simulator, cmd: Command) {
    let actor = sim.state().active_player();
    let mut restored = checkpoint(sim.state());
    let events = sim.execute(actor, cmd.clone()).unwrap();
    assert_eq!(restored.execute(actor, cmd).unwrap(), events);
    assert_eq!(restored.state(), sim.state());
}

#[test]
fn qin_wins_against_active_suspended_requeued_and_unplaced_roman_orders() {
    let r = stock_rules();
    let (mut sim, rome, china) = duel();
    let home = sites(sim.state(), rome);
    let rival = sites(sim.state(), china);
    let scout = Train(UnitKind::Scout);
    for (n, k) in [
        WonderKind::Pyramids,
        WonderKind::Oracle,
        kind("apadana"),
        kind("petra"),
    ]
    .into_iter()
    .enumerate()
    {
        let plot = home[n];
        let order = Wonder { kind: k, plot };
        stage(&mut sim, ROME, |w| {
            unlock(w, ROME, k);
            terrain(w, plot, Terrain::Desert, k == WonderKind::Oracle);
        });
        if n == 3 {
            set(&mut sim, rome, scout);
            queue(&mut sim, rome, order);
            assert!(sim.state().board().wonder_site(plot).is_none());
        } else {
            set(&mut sim, rome, order);
            stage(&mut sim, ROME, |w| {
                w.edit_city(rome, |c| {
                    c.queue[0].progress = 1199;
                    c.queue[0].fraction = 63;
                })
            });
            if n == 0 {
                queue(&mut sim, rome, scout);
            } else {
                set(&mut sim, rome, scout);
                if n == 2 {
                    queue(&mut sim, rome, order);
                }
            }
        }
        let item = prepare(&mut sim, china, rival[n], k);
        let builder = stage(&mut sim, QIN, |w| {
            w.edit_city(china, |c| {
                c.queue[0].progress = c.queue[0].cost - 100;
                c.production_overflow = 700;
            });
            let id = spawn_at(w, QIN, UnitKind::Builder, rival[n]);
            w.edit_unit(id, |u| u.charges = 1);
            id
        });
        let old = sim.state().cities().get(china).unwrap().territory.len();
        let before = sim.state().cities().get(rome).unwrap().production_salvage;
        let view = PlayerView::from_simulator(&sim, QIN).unwrap();
        assert!(
            c6_sim::economy::district_charge::prepare_wonder(
                sim.rules(),
                sim.state(),
                QIN,
                builder
            )
            .is_some()
        );
        assert_eq!(view.production_turns(china, item), Some(1));
        replay(
            &mut sim,
            Command::Unit(UnitOrder::WonderProduction { unit: builder }),
        );
        let s = sim.state();
        assert_eq!(s.wonder_city(k), Some(china));
        assert_eq!(s.cities().get(china).unwrap().territory.len(), old + 2);
        assert_eq!(s.cities().get(china).unwrap().production_overflow, 0);
        assert_eq!(
            s.units().get(builder).map(|u| u.charges),
            (n == 0).then_some(1)
        );
        if n == 0 {
            assert!(
                s.units()
                    .iter()
                    .any(|(_, u)| u.kind == UnitKind::Builder && u.owner == QIN && u.charges == 5)
            );
        }
        if k == kind("apadana") {
            assert_eq!(s.players().get(QIN).unwrap().envoys_available, 2);
        }
        let c = s.cities().get(rome).unwrap();
        assert_eq!(c.production_salvage, before + if n == 3 { 0 } else { 550 });
        assert_eq!(c.queue.len(), 1);
        assert_eq!(c.queue[0].item, scout);
        assert!(c.suspended.is_empty());
        assert!(s.board().wonder_site(plot).is_none());
        let view = PlayerView::from_simulator(&sim, ROME).unwrap();
        assert_eq!(
            view.own_city(rome)
                .into_iter()
                .flat_map(|c| c6_sim::economy::wonder_plots(
                    sim.rules(),
                    sim.state(),
                    c,
                    view.player(),
                    k
                ))
                .count(),
            0
        );
        assert_eq!(view.production_cost(rome, order), None);
        assert!(
            s.players()
                .get(QIN)
                .unwrap()
                .civic_boosts
                .contains(r.boosts.as_ref().unwrap().wonder.index())
        );
        if k == kind("petra") {
            assert_eq!(s.players().get(QIN).unwrap().envoys_available, 4);
        }
    }
}

#[test]
fn interrupted_rush_retains_the_account_and_credits_the_successor_without_overflow() {
    let (mut sim, _, city) = duel();
    let plot = sites(sim.state(), city)[0];
    let item = prepare(&mut sim, city, plot, WonderKind::Pyramids);
    let scout = Train(UnitKind::Scout);
    queue(&mut sim, city, scout);
    let unit = stage(&mut sim, QIN, |w| {
        w.edit_city(city, |c| {
            c.queue[0].progress = 21_999;
            c.queue[0].fraction = 39;
        });
        w.set_fallout(plot, 2);
        spawn_at(w, QIN, UnitKind::Builder, plot)
    });
    let view = PlayerView::from_simulator(&sim, QIN).unwrap();
    assert!(
        c6_sim::economy::district_charge::prepare_wonder(sim.rules(), sim.state(), QIN, unit)
            .is_some()
    );
    assert_eq!(view.production_cost(city, item), None);
    replay(
        &mut sim,
        Command::Unit(UnitOrder::WonderProduction { unit }),
    );
    let s = sim.state();
    assert_eq!(s.wonder_city(WonderKind::Pyramids), None);
    let c = s.cities().get(city).unwrap();
    assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
    assert_eq!(c.suspended.len(), 1);
    let saved = c.suspended[0];
    assert_eq!((saved.progress, saved.fraction), (21999, 39));
    assert_eq!(s.units().get(unit).unwrap().charges, 2);
    stage(&mut sim, QIN, |w| w.set_fallout(plot, 0));
    set(&mut sim, city, item);
    assert_eq!(sim.state().cities().get(city).unwrap().queue[0], saved);
}

#[test]
fn reopening_an_invested_artemis_site_checks_the_camp_but_continuous_work_does_not() {
    let k = kind("temple_artemis");
    let (mut sim, _, city) = duel();
    let plots = sites(sim.state(), city);
    let plot = plots
        .iter()
        .copied()
        .find(|&p| {
            plots
                .iter()
                .any(|&q| sim.state().board().geometry().distance(p, q) == 1)
        })
        .unwrap();
    let camp = plots
        .iter()
        .copied()
        .find(|&p| sim.state().board().geometry().distance(plot, p) == 1)
        .unwrap();
    stage(&mut sim, QIN, |w| {
        terrain(w, camp, Terrain::Grassland, false);
        w.set_resource(camp, ResourceKind::Deer);
        w.set_improvement(camp, c6_core::ImprovementKind::Camp);
    });
    let item = prepare(&mut sim, city, plot, k);
    let unit = stage(&mut sim, QIN, |w| {
        w.edit_city(city, |c| c.queue[0].progress = 1200);
        w.set_improvement_pillaged(camp, true);
        spawn_at(w, QIN, UnitKind::Builder, plot)
    });
    replay(
        &mut sim,
        Command::Unit(UnitOrder::WonderProduction { unit }),
    );
    let saved = sim.state().cities().get(city).unwrap().queue[0];
    assert_eq!(saved.progress, 1200 + saved.cost * 15 / 100);
    stage(&mut sim, QIN, |w| w.set_improvement_pillaged(camp, false));
    set(&mut sim, city, Train(UnitKind::Scout));
    queue(&mut sim, city, item);
    queue(&mut sim, city, Train(UnitKind::Warrior));
    stage(&mut sim, QIN, |w| w.set_improvement_pillaged(camp, true));
    cancel(&mut sim, city);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.queue[0].item, Train(UnitKind::Warrior));
    assert_eq!(c.suspended, [saved]);
    let view = PlayerView::from_simulator(&sim, QIN).unwrap();
    assert_eq!(view.production_cost(city, item), None);
    assert_eq!(
        view.own_city(city)
            .into_iter()
            .flat_map(|c| c6_sim::economy::wonder_plots(
                sim.rules(),
                sim.state(),
                c,
                view.player(),
                k
            ))
            .count(),
        0
    );
    assert!(
        sim.validate(
            QIN,
            &Command::City(CityOrder::Produce {
                append: false,
                city,
                item
            })
        )
        .is_err()
    );
    stage(&mut sim, QIN, |w| w.set_improvement_pillaged(camp, false));
    set(&mut sim, city, item);
    assert_eq!(sim.state().cities().get(city).unwrap().queue[0], saved);
}

#[test]
fn roman_chop_beats_qin_and_only_whole_investment_reaches_the_next_opening() {
    let (mut sim, rome, china) = duel();
    let plots = sites(sim.state(), rome);
    let plot = sites(sim.state(), china)[0];
    let item = prepare(&mut sim, china, plot, WonderKind::Oracle);
    let unit = stage(&mut sim, QIN, |w| spawn_at(w, QIN, UnitKind::Builder, plot));
    replay(
        &mut sim,
        Command::Unit(UnitOrder::WonderProduction { unit }),
    );
    let first = sim.state().cities().get(china).unwrap().queue[0];
    assert_eq!((first.cost, first.progress), (29000, 4350));
    cancel(&mut sim, china);
    let scout = Train(UnitKind::Scout);
    set(&mut sim, china, scout);
    queue(&mut sim, china, Train(UnitKind::Warrior));
    stage(&mut sim, QIN, |w| {
        w.edit_city(china, |c| c.queue[0].progress = c.queue[0].cost - 1500)
    });
    let _roman = prepare(&mut sim, rome, plots[0], WonderKind::Oracle);
    let builder = stage(&mut sim, ROME, |w| {
        terrain(w, plots[1], Terrain::Grassland, false);
        w.set_feature(plots[1], Feature::Woods);
        w.player_facts_mut(ROME)
            .unwrap()
            .techs
            .insert(TechKind::Mining.index());
        w.edit_city(rome, |c| c.queue[0].progress = c.queue[0].cost - 100);
        spawn_at(w, ROME, UnitKind::Builder, plots[1])
    });
    replay(
        &mut sim,
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::RemoveFeature,
        }),
    );
    let c = sim.state().cities().get(china).unwrap();
    assert!(c.suspended.is_empty());
    assert_eq!((c.production_salvage, c.production_overflow), (2150, 0));
    assert_eq!(
        PlayerView::from_simulator(&sim, QIN)
            .unwrap()
            .production_cost(china, item),
        None
    );
    assert!(sim.state().cities().get(rome).unwrap().production_overflow > 0);
    // Begin the next Chinese activation. Salvage joins carried production once,
    // but only the new turn yield can itself generate fresh overflow.
    stage(&mut sim, ROME, |w| {
        w.player_mut(ROME)
            .unwrap()
            .set_current_tech(Some(TechKind::Pottery));
        w.player_mut(ROME)
            .unwrap()
            .set_current_civic(Some(CivicKind::CodeOfLaws));
    });
    set(&mut sim, rome, Train(UnitKind::Warrior));
    replay(&mut sim, Command::EndTurn);
    let c = sim.state().cities().get(china).unwrap();
    assert_eq!(c.queue[0].item, Train(UnitKind::Warrior));
    assert_eq!(
        (
            c.production_salvage,
            c.production_overflow,
            c.overflow_fraction
        ),
        (0, 0, 0)
    );
    assert_eq!(c.queue[0].progress, 0);
}

#[test]
fn a_race_lost_by_capture_abandons_only_the_unfinished_site() {
    let (mut sim, rome, china) = duel();
    let plots = sites(sim.state(), china);
    let p = sites(sim.state(), rome)[0];
    let item = prepare(&mut sim, rome, p, WonderKind::Oracle);
    prepare(&mut sim, china, plots[0], WonderKind::Pyramids);
    let builder = stage(&mut sim, QIN, |w| {
        w.edit_city(china, |c| c.queue[0].progress = 21900);
        spawn_at(w, QIN, UnitKind::Builder, plots[0])
    });
    replay(
        &mut sim,
        Command::Unit(UnitOrder::WonderProduction { unit: builder }),
    );
    prepare(&mut sim, china, plots[1], WonderKind::Oracle);
    stage(&mut sim, QIN, |w| {
        w.edit_city(china, |c| c.queue[0].progress = 16000)
    });
    cancel(&mut sim, china);
    let center = sim.state().cities().get(china).unwrap().plot;
    let (attacker, roman) = stage(&mut sim, ROME, |w| {
        w.set_war(ROME, QIN, true);
        w.edit_city(china, |c| c.hp = 1);
        terrain(w, plots[2], Terrain::Plains, false);
        let attacker = spawn_at(w, ROME, UnitKind::Warrior, plots[2]);
        let roman = spawn_at(w, ROME, UnitKind::Builder, p);
        (attacker, roman)
    });
    replay(
        &mut sim,
        Command::Combat(CombatOrder::Attack {
            attacker,
            mode: AttackMode::Melee,
            plot: center,
        }),
    );
    let s = sim.state();
    assert_eq!(s.cities().get(china).unwrap().owner, ROME);
    assert_eq!(s.wonder_city(WonderKind::Pyramids), Some(china));
    assert_eq!(s.units().get(roman).unwrap().charges, 4);
    // The original free worker stood in the center. Combat captures it
    // before ownership changes, without granting Rome a new worker.
    let extra: Vec<_> = s
        .units()
        .iter()
        .filter(|(id, u)| *id != roman && u.kind == UnitKind::Builder && u.owner == ROME)
        .map(|(id, _)| s.captured_from(id))
        .collect();
    assert_eq!(extra, [Some(QIN)]);
    assert!(s.board().wonder_site(plots[1]).is_none());
    assert!(s.cities().get(china).unwrap().suspended.is_empty());
    assert_eq!(s.board().wonder_site(p).unwrap().city, rome);
    let kept = s.cities().get(rome).unwrap();
    assert_eq!(kept.queue[0].item, item);
    assert_eq!(kept.production_salvage, 0);
}

#[test]
fn wall_yields_survive_frontier_growth_but_new_interior_segments_are_illegal() {
    let r = stock_rules();
    let wall = r
        .improvements
        .iter()
        .find(|d| d.build_on_frontier)
        .unwrap()
        .kind;
    let (mut sim, _, city) = duel();
    let plots = sites(sim.state(), city);
    let g = sim.state().board().geometry();
    let a = plots
        .iter()
        .copied()
        .find(|&p| plots.iter().any(|&q| g.distance(p, q) == 1))
        .unwrap();
    let b = plots
        .iter()
        .copied()
        .find(|&q| g.distance(a, q) == 1)
        .unwrap();
    let [first, second] = stage(&mut sim, QIN, |w| {
        let p = w.player_facts_mut(QIN).unwrap();
        p.techs.insert(TechKind::Masonry.index());
        let p = w.player_mut(QIN).unwrap();
        p.set_gold(100_000);
        [a, b].map(|p| {
            terrain(w, p, Terrain::Grassland, false);
            spawn_at(w, QIN, UnitKind::Builder, p)
        })
    });
    let improve = |builder| {
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: wall,
        })
    };
    let base = economy::plot_yields(r, sim.state(), a, Some(QIN));
    replay(&mut sim, improve(first));
    assert_eq!(
        economy::plot_yields(r, sim.state(), a, Some(QIN)) - base,
        Yields::whole(0, 0, 2, 0, 0, 0)
    );
    let mut closed = checkpoint(sim.state());
    replay(&mut sim, improve(second));
    for (s, center) in [(&mut closed, b), (&mut sim, a)] {
        for plot in s
            .state()
            .board()
            .geometry()
            .neighbors_raw(center)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if s.state().board().owner(plot).is_none() {
                s.execute(QIN, Command::City(CityOrder::PurchasePlot { city, plot }))
                    .unwrap();
            }
        }
        assert!(
            s.state()
                .board()
                .geometry()
                .neighbors_raw(center)
                .into_iter()
                .filter_map(PlotId::into_option)
                .all(|p| s.state().board().owner(p) == Some(QIN))
        );
    }
    assert!(closed.validate(QIN, &improve(second)).is_err());
    assert!(
        !PlayerView::from_simulator(&closed, QIN)
            .unwrap()
            .legal_improvements(second)
            .contains(&wall)
    );
    stage(&mut sim, QIN, |w| {
        w.player_facts_mut(QIN)
            .unwrap()
            .techs
            .insert(TechKind::Castles.index());
    });
    assert_eq!(
        economy::plot_yields(r, sim.state(), a, Some(QIN)) - base,
        Yields::whole(0, 0, 4, 0, 2, 0)
    );
}

#[test]
fn one_tick_of_investment_changes_which_libraries_can_resume() {
    let k = kind("great_library");
    let (mut sim, _, city) = duel();
    let plots = sites(sim.state(), city);
    let g = sim.state().board().geometry();
    let plot = plots
        .iter()
        .copied()
        .find(|&p| plots.iter().any(|&q| g.distance(p, q) == 1))
        .unwrap();
    let campus = plots
        .iter()
        .copied()
        .find(|&p| g.distance(plot, p) == 1)
        .unwrap();
    stage(&mut sim, QIN, |w| {
        terrain(w, campus, Terrain::Grassland, false);
        build(
            w,
            city,
            District {
                kind: c6_core::DistrictKind::Campus,
                plot: campus,
            },
        );
        w.add_city_building(city, BuildingKind::Library);
    });
    let item = prepare(&mut sim, city, plot, k);
    for fraction in [0, 25] {
        let mut attempt = checkpoint(sim.state());
        stage(&mut attempt, QIN, |w| {
            w.edit_city(city, |c| c.queue[0].fraction = fraction)
        });
        cancel(&mut attempt, city);
        stage(&mut attempt, QIN, |w| w.set_fallout(campus, 2));
        let view = PlayerView::from_simulator(&attempt, QIN).unwrap();
        assert_eq!(view.production_cost(city, item).is_some(), fraction != 0);
        assert_eq!(
            view.own_city(city)
                .into_iter()
                .flat_map(|c| c6_sim::economy::wonder_plots(
                    attempt.rules(),
                    attempt.state(),
                    c,
                    view.player(),
                    k
                ))
                .count(),
            usize::from(fraction != 0)
        );
        let cmd = Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        });
        assert_eq!(attempt.validate(QIN, &cmd).is_ok(), fraction != 0);
        if fraction != 0 {
            replay(&mut attempt, cmd);
            assert_eq!(
                attempt.state().cities().get(city).unwrap().queue[0].fraction,
                25
            );
            stage(&mut attempt, QIN, |w| {
                w.pillage_building(city, BuildingKind::Library)
            });
            assert_eq!(
                PlayerView::from_simulator(&attempt, QIN)
                    .unwrap()
                    .production_cost(city, item),
                None
            );
        }
    }
}

#[test]
fn turn_completion_drops_a_blocked_roman_fallback_before_storing_salvage() {
    let r = stock_rules();
    let (mut sim, rome, china) = duel();
    let home = sites(sim.state(), rome);
    let plot = sites(sim.state(), china)[0];
    let item = prepare(&mut sim, china, plot, WonderKind::Pyramids);
    stage(&mut sim, QIN, |w| {
        w.edit_city(china, |c| c.queue[0].progress = 21_999)
    });
    prepare(&mut sim, rome, home[1], WonderKind::Oracle);
    stage(&mut sim, ROME, |w| {
        w.edit_city(rome, |c| c.queue[0].progress = 1300)
    });
    prepare(&mut sim, rome, home[0], WonderKind::Pyramids);
    let oracle = Wonder {
        kind: WonderKind::Oracle,
        plot: home[1],
    };
    queue(&mut sim, rome, oracle);
    queue(&mut sim, rome, Train(UnitKind::Warrior));
    stage(&mut sim, ROME, |w| {
        w.edit_city(rome, |c| c.queue[0].progress = 5799);
        w.set_fallout(home[1], 3);
        w.player_mut(ROME)
            .unwrap()
            .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
        let p = w.player_mut(ROME).unwrap();
        p.set_current_tech(Some(TechKind::Pottery));
        p.set_current_civic(Some(CivicKind::CodeOfLaws));
    });
    let view = PlayerView::from_simulator(&sim, QIN).unwrap();
    assert_eq!(view.production_turns(china, item), Some(1));
    let mut met = checkpoint(sim.state());
    stage(&mut met, ROME, |w| w.set_met(ROME, QIN));
    replay(&mut met, Command::EndTurn);
    let fact = PlayerView::from_simulator(&met, ROME)
        .unwrap()
        .knowledge()
        .unwrap()
        .wonders
        .iter()
        .find(|fact| fact.kind == WonderKind::Pyramids)
        .unwrap();
    assert_eq!((fact.builder, fact.plot), (Some(QIN), None));
    replay(&mut sim, Command::EndTurn);
    let s = sim.state();

    let knowledge = PlayerView::from_simulator(&sim, ROME)
        .unwrap()
        .knowledge()
        .unwrap();
    let pyramids = knowledge
        .wonders
        .iter()
        .find(|fact| fact.kind == WonderKind::Pyramids)
        .unwrap();
    assert_eq!((pyramids.builder, pyramids.plot), (None, None));
    assert_eq!(s.wonder_city(WonderKind::Pyramids), Some(china));
    assert_eq!(s.cities().get(china).unwrap().queue.len(), 0);
    assert!(
        s.players()
            .get(QIN)
            .unwrap()
            .civic_boosts
            .contains(r.boosts.as_ref().unwrap().wonder.index())
    );
    let c = s.cities().get(rome).unwrap();
    assert_eq!(c.queue[0].item, Train(UnitKind::Warrior));
    assert_eq!(c.suspended[0].item, oracle);
    assert_eq!(c.suspended[0].progress, 1300);
    assert_eq!(c.production_salvage, 2850);
    assert_eq!(s.board().wonder_site(home[1]).unwrap().city, rome);
    stage(&mut sim, ROME, |w| w.set_met(ROME, QIN));
    let fact = PlayerView::from_simulator(&sim, ROME)
        .unwrap()
        .knowledge()
        .unwrap()
        .wonders
        .iter()
        .find(|fact| fact.kind == WonderKind::Pyramids)
        .unwrap();
    assert_eq!((fact.builder, fact.plot), (None, None));
}
