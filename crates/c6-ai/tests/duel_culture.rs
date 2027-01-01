//! README Duel. Both warriors head for the map center. Qin pursues science
//! and grants access, while Rome builds a Holy Site and a Theater Square.
use c6_ai::{HeuristicPolicy, MatchSnapshot, NpcDriver, Policy};
use c6_core::{BeliefId, BuildingKind, CivicKind, DistrictKind, TechKind, UnitKind};
use c6_core::{PlayerId, PlotId, Rng};
use c6_rules::Leader;
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::state::{PlayerKind, ProductionItem::*, VictoryKind};
use c6_sim::{
    CityOrder, Command, MovementOrder, Obligation, ProgressionOrder, ReligionOrder, Simulator,
    UnitOrder,
    diplomacy::deals::Order::{Accept, Offer},
    progression::works::Order::Create,
};
use c6_view::PlayerView;

#[path = "campaign/finish.rs"]
mod finish;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);

fn direct(
    sim: &Simulator,
    v: &PlayerView<'_>,
    rng: &mut Rng,
    center: PlotId,
    marched: bool,
) -> Command {
    let rome = v.actor() == ROME;
    let city = v.player().capital;
    if city.is_none() {
        let settler = v
            .owned_units()
            .find(|(_, u)| u.kind == UnitKind::Settler)
            .unwrap()
            .0;
        return Command::Unit(UnitOrder::FoundCity {
            settler,
            name: if rome { "Rome" } else { "Chang'an" }.into(),
        });
    }
    if let Some(o) = v.iter_obligations().next() {
        match o {
            Obligation::ChooseTech => {
                let tech = v
                    .iter_available_techs()
                    .min_by_key(|&t| {
                        [
                            TechKind::Pottery,
                            TechKind::Irrigation,
                            TechKind::Astrology,
                            TechKind::Writing,
                            TechKind::Mining,
                        ]
                        .iter()
                        .position(|&x| t == x)
                        .unwrap_or(10)
                    })
                    .unwrap();
                return Command::Progression(ProgressionOrder::ChooseTech { tech });
            }
            Obligation::ChooseCivic => {
                let civic = v
                    .iter_available_civics()
                    .min_by_key(|&c| {
                        [
                            CivicKind::ForeignTrade,
                            CivicKind::Mysticism,
                            CivicKind::DramaAndPoetry,
                            CivicKind::EarlyEmpire,
                        ]
                        .iter()
                        .position(|&x| c == x)
                        .unwrap_or(10)
                    })
                    .unwrap();
                return Command::Progression(ProgressionOrder::ChooseCivic { civic });
            }
            Obligation::ChooseProduction(city) => {
                let item = v
                    .iter_producible_items(city)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .min_by_key(|&item| match item {
                        RepairDistrict(_) | RepairBuilding(_) => 0,
                        District { kind, .. } if rome && kind == DistrictKind::TheaterSquare => 0,
                        Building(b) if rome && b == BuildingKind::Amphitheater => 1,
                        Building(b) if rome && b == BuildingKind::AncientWalls => 1,
                        Wonder { kind, .. } if rome && kind == c6_core::WonderKind::Oracle => 2,
                        Wonder { .. } if rome => 3,
                        District { kind, .. } if rome && kind == DistrictKind::HolySite => 3,
                        Building(b) if rome && b == BuildingKind::Shrine => 4,
                        District { kind, .. } if !rome && kind == DistrictKind::Campus => 4,
                        Building(b) if b == BuildingKind::Library || b == BuildingKind::Granary => {
                            5
                        }
                        Project(k)
                            if rome
                                && v.rules().project(k).key == "holy_site_prayers"
                                && v.player().religion.is_none() =>
                        {
                            5
                        }
                        Project(k)
                            if rome && v.rules().project(k).key == "theater_square_festival" =>
                        {
                            5
                        }
                        Project(_) => 6,
                        Unit(k) if k == UnitKind::Warrior => 7,
                        Unit(k) if k == UnitKind::Builder => 8,
                        _ => 10,
                    })
                    .unwrap();
                return Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item,
                });
            }
            _ => return HeuristicPolicy::new().choose_command(v, rng),
        }
    }
    let home = v.own_city(city).unwrap();
    if rome {
        // Grow into the second specialty district and buy the venue as
        // soon as the Theater Square opens, leaving production for wonders.
        for item in [
            Building(BuildingKind::Granary),
            Building(BuildingKind::Amphitheater),
            Building(BuildingKind::Shrine),
        ] {
            if v.purchase_cost(city, item, c6_sim::economy::Currency::Gold)
                .is_some_and(|cost| cost <= v.player().gold)
            {
                return Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item,
                });
            }
        }
    }
    if rome && let Some(target) = v.iter_site_strikes(StrikeSite::City(city)).next() {
        return Command::Combat(c6_sim::CombatOrder::Strike(StrikeSite::City(city), target));
    }
    if rome {
        for (unit, _) in v
            .owned_units()
            .filter(|(_, u)| u.kind == UnitKind::Warrior && !u.movement.is_zero())
        {
            if let Some(promotion) = v.iter_legal_promotions(unit).next() {
                return Command::Unit(UnitOrder::PromoteUnit { unit, promotion });
            }
            if let Some(attack) = v.iter_legal_attacks(unit).next() {
                return Command::Combat(c6_sim::CombatOrder::Attack {
                    attacker: unit,
                    mode: attack.mode,
                    plot: attack.target_plot,
                });
            }
            if !marched
                && v.own_unit(unit)
                    .is_some_and(|u| c6_sim::movement::orders::observed_crowded(sim.state(), u))
                && let Some(to) = v.iter_legal_step_moves(unit).next()
            {
                return Command::Movement(MovementOrder::MoveUnit { unit, to });
            }
        }
    }
    let spark = v
        .rules()
        .beliefs
        .iter()
        .find(|b| b.key == "divine_spark")
        .unwrap()
        .id;
    if rome && v.available_pantheons().contains(&spark) {
        return Command::Religion(ReligionOrder::FoundPantheon { belief: spark });
    }
    if rome
        && let Some((prophet, _)) = v.owned_units().find(|(id, _)| {
            c6_sim::progression::religion::founding_site(sim.state(), v.actor(), *id).is_ok()
                && !c6_sim::progression::religion::belief_claimed(sim.state(), BeliefId::Tithe)
        })
    {
        return Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief: BeliefId::Tithe,
            follower_belief: BeliefId::WorkEthic,
        });
    }
    if !marched
        && let Some((unit, u)) = v
            .owned_units()
            .find(|(_, u)| u.kind == UnitKind::GreatProphet && !u.movement.is_zero())
        && let Some(destination) = home.building_plot(BuildingKind::Shrine)
        && u.plot != destination
        && v.can_queue_move_to(unit, destination)
    {
        return Command::Movement(MovementOrder::MoveTo { unit, destination });
    }
    if rome
        && sim
            .state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.partner(v.actor()).is_some() && !(d.active && sim.state().is_at_war(d.from, d.to))
            })
            .any(|d| !d.active && d.from == QIN)
    {
        return Command::Deal(Accept { from: QIN });
    }
    if !rome
        && v.has_met(ROME)
        && v.player().has_civic(CivicKind::EarlyEmpire)
        && sim
            .state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.partner(v.actor()).is_some() && !(d.active && sim.state().is_at_war(d.from, d.to))
            })
            .next()
            .is_none()
    {
        let mut terms = c6_sim::state::diplomacy::Terms::default();
        terms.give.open_borders = true;
        return Command::Deal(Offer { to: ROME, terms });
    }
    if !marched
        && !v.has_met(if rome { QIN } else { ROME })
        && let Some((unit, _)) = v.owned_units().find(|(id, u)| {
            u.kind == UnitKind::Warrior
                && !u.movement.is_zero()
                && u.plot != center
                && v.can_queue_move_to(*id, center)
        })
    {
        return Command::Movement(MovementOrder::MoveTo {
            unit,
            destination: center,
        });
    }
    for (creator, u) in v
        .owned_units()
        .filter(|(_, u)| u.kind == UnitKind::GreatWriter && !u.movement.is_zero())
    {
        if let Some(work) = v.creatable_work(creator) {
            return Command::GreatWork(Create {
                creator,
                slot: work.slot,
            });
        }
        // Use the two writing slots after the palace fills.
        if !marched
            && home.works.len() < 3
            && let Some(destination) = home.building_plot(BuildingKind::Amphitheater)
            && u.plot != destination
            && v.can_queue_move_to(creator, destination)
        {
            return Command::Movement(MovementOrder::MoveTo {
                unit: creator,
                destination,
            });
        }
    }
    Command::EndTurn
}
fn reload(sim: &mut Simulator, npc: &mut NpcDriver, rng: &mut Rng) {
    let snapshot = MatchSnapshot {
        state: sim.snapshot(),
        npc_ai: npc.state().clone(),
        policy_rng: *rng,
    };
    let bytes = bincode::serialize(&snapshot).unwrap();
    let resumed: MatchSnapshot = bincode::deserialize(&bytes).unwrap();
    assert_eq!(snapshot, resumed);
    *sim = Simulator::from_snapshot(resumed.state);
    *npc = NpcDriver::from_state(resumed.npc_ai);
    *rng = resumed.policy_rng;
}

// RecordTourism accumulates unmodified local output here. ComputeTourismOn
// applies the border bonus to the sum, retaining fractions between turns.
#[derive(Debug, Default)]
struct Ledger {
    sampled: u32,
    local: i64,
    foreign_q8: i64,
    closed: bool,
    open: bool,
    trailing: bool,
    restarted: bool,
}

impl Ledger {
    fn opening(&mut self, sim: &Simulator) {
        let s = sim.state();
        let v = PlayerView::from_simulator(sim, ROME).unwrap();
        let p = v.player();
        let q = PlayerView::from_simulator(sim, QIN).unwrap();
        let locations = &p.tourism.locations;
        let local: i64 = locations.iter().map(|l| i64::from(l.lifetime)).sum();
        let base = local - self.local;
        let access = s.diplomacy().has_open_borders(QIN, ROME);
        if base > 0 {
            assert!(v.has_met(QIN));
            self.closed |= !access;
            self.open |= access;
        }
        self.local = local;
        self.sampled = v.turn();
        self.foreign_q8 += base * if access { 320 } else { 256 };
        let fraction = p.tourism.from.get(QIN.index()).map_or(0, |f| f.fraction_q8);
        assert_eq!(
            p.cumulative_tourism[QIN.index()] * 256 + i64::from(fraction),
            self.foreign_q8,
            "turn {}",
            v.turn()
        );

        let supply = q.player().lifetime_culture / 10_000;
        let visitors = (self.foreign_q8 / 256 / 400).min(supply);
        let domestic = supply - visitors;
        assert_eq!(
            c6_sim::progression::culture::domestic_tourists(sim.state(), QIN),
            domestic
        );
        assert_eq!(
            c6_sim::progression::culture::visiting_tourists(sim.state(), v.actor()),
            visitors
        );
        assert_eq!(
            locations.iter().map(|l| i64::from(l.visitors)).sum::<i64>(),
            visitors
        );
        // One visitor also leaves the domestic pool. With odd supply the
        // margin can go straight from one behind to one ahead.
        self.trailing |= visitors > 0 && visitors <= domestic;
        assert_eq!(
            v.player().tourism.dominant_over.contains(QIN.index()),
            visitors > domestic
        );
        assert!(s.victory().is_none());
    }
}

fn check_sources(sim: &Simulator) {
    let v = PlayerView::from_simulator(sim, ROME).unwrap();
    let p = v.player();
    let city = p.capital;
    let home = v.own_city(city).unwrap();
    // Babylon adds its writers after XP2 reduces the earlier writing yields.
    let base: i32 = home
        .works
        .iter()
        .map(|work| {
            assert_eq!(work.kind, c6_rules::WorkKind::Writing);
            let writer = work
                .authorship
                .expect("authored writing")
                .id
                .person
                .definition()
                .unwrap();
            match writer.key {
                "valmiki" | "rumi" | "beatrix_potter" | "gabriela_mistral" => 4,
                _ => 2,
            }
        })
        .sum();
    let writing = base * if p.has_tech(TechKind::Printing) { 2 } else { 1 };
    assert_eq!(v.work_tourism(city), Some(writing));
    let holy = if p.religion.is_some() { 8 } else { 0 };
    let wonders: i32 = v
        .rules()
        .wonders
        .iter()
        .filter(|w| sim.state().wonder_city(w.kind) == Some(city))
        .map(|w| 2 + (p.era as i32 - w.era as i32).max(0))
        .sum();
    assert_eq!(
        v.city_tourism(city),
        Some(holy + writing + wonders),
        "turn {}",
        v.turn()
    );
}

#[test]
fn holy_city_and_writings_win_the_duel_at_the_next_major_activation() {
    let mut sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut npc = NpcDriver::new();
    let mut rng = sim.state().rng().policy;
    let center = sim.state().board().geometry().plot_at(22, 12).unwrap();
    let mut marched = [0; 2];
    let mut ledger = Ledger::default();
    // Bound each activation like MatchRunner. Total NPC orders vary with
    // army size, while the campaign must still finish in the stock 500 turns.
    let mut activation = None;
    let mut orders = 0;
    assert_eq!(sim.state().end_turn(), Some(501));
    let mut commands = 0u64;
    loop {
        commands += 1;
        let actor = sim.state().active_player();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let t = v.turn();
        if activation != Some((t, actor)) {
            activation = Some((t, actor));
            orders = 0;
        }
        orders += 1;
        assert!(
            t <= 500 && orders <= 128 && commands <= 20_000,
            "turn {t}, {actor:?}, order {orders}, command {commands}: {ledger:?}"
        );
        if v.player().kind != PlayerKind::Major {
            sim.execute_decision(actor, npc.decide(&sim)).unwrap();
            continue;
        }
        npc.observe_major(&v);
        if actor == ROME && ledger.sampled != t && sim.state().congress().agenda.is_empty() {
            ledger.opening(&sim);
        }
        let cmd = direct(&sim, &v, &mut rng, center, marched[actor.index()] == t);
        if matches!(cmd, Command::Movement(_)) {
            marched[actor.index()] = t;
        }
        if cmd == Command::EndTurn {
            npc.finish_major(&v);
        }
        let end = actor == ROME && cmd == Command::EndTurn;
        if end {
            check_sources(&sim);
        }
        let won = end && v.player().tourism.dominant_over.contains(QIN.index());
        if won {
            finish::replay(&mut sim, cmd);
            finish::check(&sim, ROME, VictoryKind::Culture, t, Some(QIN));
            let v = PlayerView::from_simulator(&sim, ROME).unwrap();
            let city = v.player().capital;
            assert!(
                ledger.trailing && ledger.open && ledger.closed && ledger.restarted,
                "{ledger:?}, works {}, wonder {}, religion {:?}",
                v.own_city(city).unwrap().works.len(),
                v.owns_wonder_in(city),
                v.player().religion
            );
            assert!(v.owns_wonder_in(city) && v.player().religion.is_some());
            assert_eq!(v.own_city(city).unwrap().works.len(), 5);
            eprintln!(
                "Culture won on {t} after {commands} commands, {} / 256 tourism",
                ledger.foreign_q8
            );
            return;
        }
        sim.execute(actor, cmd.clone())
            .unwrap_or_else(|e| panic!("{t} {actor:?} {cmd:?} {e:?}"));
        assert!(sim.state().victory().is_none());
        if end
            && !ledger.restarted
            && ledger.foreign_q8 % 256 != 0
            && ledger.foreign_q8 >= 400 * 256
        {
            reload(&mut sim, &mut npc, &mut rng);
            ledger.restarted = true;
        }
    }
}

#[path = "duel_culture/artifacts.rs"]
mod artifacts;
