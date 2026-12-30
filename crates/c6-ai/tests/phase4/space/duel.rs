//! The README map and roster, with a controlled late-game economy. Every
//! district, project, activation and turn after setup is a simulator command.
use super::*;
use c6_ai::{HeuristicPolicy, NpcDriver, Policy};
use c6_core::{DistrictKind, ProjectKind, ResourceKind, UnitKind};
use c6_rules::{
    Era, GovernorPromotion, Leader,
    great_people::{actions::Legacy, individuals},
};
use c6_sim::state::{Phase, ProductionItem};
use c6_sim::{
    Decision, MatchConfig,
    progression::great_people::{self, Order::Recruit},
};

fn setup() -> (Simulator, CityId, PlotId) {
    let r = stock_rules();
    let mut sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let settler = sim
        .state()
        .players()
        .get(A)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.state().units().get(id).unwrap().kind == UnitKind::Settler)
        .unwrap();
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Rome".into(),
        }),
    )
    .unwrap();
    let city = sim.state().players().get(A).unwrap().capital;
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(340);
    w.set_world_era(Era::Future);
    for id in [A, B] {
        w.edit_player(id, |player| player.set_lifetime_culture(3_000_000));
    }
    w.edit_congress(|congress| congress.next_session = 370);
    w.edit_player_facts(A, |p| {
        for t in &r.techs {
            if !t.repeatable {
                p.techs.insert(t.kind.index());
            }
        }
        for c in &r.civics {
            if !c.repeatable {
                p.civics.insert(c.kind.index());
            }
        }
    });
    w.edit_player(A, |p| {
        p.set_current_civic(None);
        p.set_gold(3_000_000);
        p.strategic_stock[ResourceKind::Aluminum.index()] = 30;
    });
    let title = GovernorPromotion::Contractor;
    let g = title.governor();
    w.edit_governors(A, |gov, posts| {
        gov.earned[g as usize] = 1 | title.bit() | title.prerequisites();
        posts[g as usize] = city;
        gov.sites.push((g, city, 5));
    });
    w.add_city_building(
        city,
        r.buildings
            .iter()
            .find(|b| b.key == "gov_science")
            .unwrap()
            .kind,
    );
    for bonus in [
        Legacy::SpaceProduction,
        Legacy::SpaceEngineering,
        Legacy::RocketEngineering,
    ] {
        w.retire_person(A, bonus);
    }
    great_people::initialize(&mut w);
    for key in ["sergei_korolev", "carl_sagan"] {
        let (person, d) = individuals().find(|(_, d)| d.key == key).unwrap();
        w.great_people_mut().current[d.class as usize]
            .as_mut()
            .unwrap()
            .person = person;
        let cost = w.state().great_people().offer(d.class).unwrap().cost;
        w.change_person_points(A, d.class, cost * 100);
    }
    let site = w
        .state()
        .cities()
        .get(city)
        .unwrap()
        .territory
        .iter()
        .copied()
        .find(|&plot| {
            economy::can_produce(
                r,
                w.state(),
                city,
                District {
                    kind: DistrictKind::Spaceport,
                    plot,
                },
            )
            .is_ok()
        })
        .unwrap();
    (Simulator::from_snapshot(s), city, site)
}

struct Flight {
    sim: Simulator,
    city: CityId,
    site: PlotId,
    npc: NpcDriver,
    rng: c6_core::Rng,
    orders: Vec<(PlayerId, Decision)>,
}
impl Flight {
    fn send(&mut self, order: impl Into<Decision>) {
        let cmd = order.into();
        let actor = self.sim.state().active_player();
        self.sim
            .execute_decision(actor, cmd.clone())
            .unwrap_or_else(|e| panic!("turn {} {actor:?} {cmd:?} {e:?}", self.sim.state().turn()));
        self.orders.push((actor, cmd));
    }
    fn round(&mut self) {
        let turn = self.sim.state().turn();
        let mut policies = [HeuristicPolicy::new(), HeuristicPolicy::new()];
        for _ in 0..256 {
            let actor = self.sim.state().active_player();
            if self.sim.state().victory().is_some()
                || actor == A
                    && self.sim.state().turn() > turn
                    && self.sim.state().congress().agenda.is_empty()
            {
                return;
            }
            let v = PlayerView::from_simulator(&self.sim, actor).unwrap();
            let cmd = if actor == A && v.iter_obligations().next().is_none() {
                Command::EndTurn.into()
            } else if actor == A || actor == B {
                policies[actor.index()]
                    .choose_command(&v, &mut self.rng)
                    .into()
            } else {
                self.npc.decide(&self.sim)
            };
            self.send(cmd);
        }
        panic!("round did not finish");
    }
    fn start(&mut self, k: c6_core::ProjectKind) {
        self.send(Command::City(CityOrder::Produce {
            append: false,
            city: self.city,
            item: Project(k),
        }));
    }
    fn latest(&self) -> UnitId {
        *self
            .sim
            .state()
            .players()
            .get(A)
            .unwrap()
            .units
            .last()
            .unwrap()
    }
    fn deploy(&mut self, id: UnitId) {
        self.send(Command::Movement(MovementOrder::MoveUnit {
            unit: id,
            to: self.site,
        }));
        if self.sim.state().units().get(id).unwrap().movement.is_zero() {
            self.round();
        }
    }
    fn rush(&mut self, key: &str) {
        let person = individuals().find(|(_, d)| d.key == key).unwrap().0;
        self.send(Command::GreatPerson(Recruit(person)));
        let unit = self.latest();
        self.deploy(unit);
        self.send(Command::Unit(UnitOrder::ActivateGreatPerson { unit }));
        let c = self.sim.state().cities().get(self.city).unwrap();
        assert_eq!((c.production_overflow, c.overflow_fraction), (0, 0));
        assert!(c.queue.is_empty());
    }
    fn builders(&mut self, k: c6_core::ProjectKind) {
        self.start(k);
        let builder = UnitKind::Builder;
        for _ in 0..7 {
            self.send(Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Gold,
                city: self.city,
                item: ProductionItem::Unit(builder),
            }));
            let unit = self.latest();
            self.round();
            if self
                .sim
                .state()
                .cities()
                .get(self.city)
                .unwrap()
                .queue
                .is_empty()
            {
                return;
            }
            self.deploy(unit);
            self.send(Command::Unit(UnitOrder::ProjectProduction { unit }));
            if self
                .sim
                .state()
                .cities()
                .get(self.city)
                .unwrap()
                .queue
                .is_empty()
            {
                return;
            }
        }
        panic!("unfinished {k:?}");
    }
}

#[test]
fn seeded_duel_launches_from_scratch_then_replays_to_science_victory() {
    let (sim, city, site) = setup();
    let rng = sim.state().rng().policy;
    let mut f = Flight {
        sim,
        city,
        site,
        rng,
        npc: NpcDriver::new(),
        orders: Vec::new(),
    };
    let port = District {
        kind: DistrictKind::Spaceport,
        plot: site,
    };
    let can = |s: &Simulator, k| {
        s.validate(
            A,
            &Command::City(CityOrder::Produce {
                append: false,
                city,
                item: Project(k),
            }),
        )
        .is_ok()
    };
    assert!(!can(&f.sim, ProjectKind::EarthSatellite));
    let gold = f.sim.state().players().get(A).unwrap().gold;
    f.send(Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Gold,
        city,
        item: port,
    }));
    assert_eq!(gold - f.sim.state().players().get(A).unwrap().gold, 720000);
    assert!(!can(&f.sim, ProjectKind::MoonLanding));
    f.start(ProjectKind::EarthSatellite);
    f.rush("sergei_korolev");
    assert_eq!(
        f.sim
            .state()
            .players()
            .get(A)
            .unwrap()
            .discovered
            .count_ones() as usize,
        f.sim.state().board().plot_count()
    );
    f.builders(ProjectKind::MoonLanding);
    f.builders(ProjectKind::MarsColony);
    assert!(!can(&f.sim, ProjectKind::LagrangeLaser));
    f.start(ProjectKind::Exoplanet);
    f.rush("carl_sagan");
    let p = f.sim.state().players().get(A).unwrap();
    assert_eq!((p.space.space_stage, p.space.expedition_distance), (4, 0));
    f.builders(ProjectKind::LagrangeLaser);
    assert_eq!(
        f.sim
            .state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Aluminum),
        0
    );
    assert!(!can(&f.sim, ProjectKind::LagrangeLaser));
    let snapshot = bincode::serialize(f.sim.state()).unwrap();
    f.orders.clear();
    let mut distance = f
        .sim
        .state()
        .players()
        .get(A)
        .unwrap()
        .space
        .expedition_distance;
    while distance < 50 {
        assert!(f.sim.state().victory().is_none());
        f.round();
        distance += 2;
        assert_eq!(
            f.sim
                .state()
                .players()
                .get(A)
                .unwrap()
                .space
                .expedition_distance,
            distance,
            "turn {} result {:?}",
            f.sim.state().turn(),
            f.sim.state().victory()
        );
    }
    assert_eq!(f.sim.state().phase(), Phase::Finished);
    let victory = f.sim.state().victory().unwrap();
    assert_eq!(
        (victory.winner, victory.kind, victory.turn),
        (A, VictoryKind::Science, f.sim.state().turn())
    );
    assert!(victory.turn < 500);
    let mut replay = Simulator::from_snapshot(bincode::deserialize(&snapshot).unwrap());
    assert!(f.orders.iter().any(|(_, d)| d.has_draws()));
    for (actor, cmd) in f.orders {
        replay.execute_decision(actor, cmd).unwrap();
    }
    assert!(replay.state() == f.sim.state());
}
