//! The README Duel from its first command. Qin buys the floodplain west of
//! his capital. Rome races Stonehenge with Divine Spark and Holy Site Prayers.
use c6_ai::{HeuristicPolicy, MatchSnapshot, NpcDriver, Policy};
use c6_core::{BeliefId, PlayerId, Rng};
use c6_core::{BuildingKind, CivicKind, DistrictKind, PolicyKind, TechKind, UnitKind, WonderKind};
use c6_rules::{
    CityState::{self, Bologna, Zanzibar},
    Feature,
    GovernorKind::Amani,
    GreatPersonClass::Prophet,
    Leader, ProjectYield,
};
use c6_sim::state::{
    PlayerKind,
    ProductionItem::*,
    income::{CENT, TICK},
};
use c6_sim::{
    CityOrder, CombatOrder, Command, DiplomacyOrder, MovementOrder, Obligation,
    ProgressionOrder as PolicyOrder, ReligionOrder, Simulator, UnitOrder,
    progression::great_people::Order,
};
use c6_view::PlayerView;

#[path = "campaign/finish.rs"]
mod finish;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);
const GP: usize = Prophet as usize;

fn belief(v: &PlayerView<'_>, key: &str) -> BeliefId {
    v.rules().beliefs.iter().find(|b| b.key == key).unwrap().id
}

fn qin_neighbor(sim: &Simulator, v: &PlayerView<'_>) -> Option<PlayerId> {
    v.iter_known_players()
        .find(|&(id, _, _)| {
            matches!(
                sim.state()
                    .players()
                    .get(id)
                    .filter(|_| id == v.actor() || v.has_met(id))
                    .and_then(|p| p.city_state),
                Some(Bologna | Zanzibar)
            )
        })
        .map(|p| p.0)
}

fn china(sim: &Simulator, v: &PlayerView<'_>) -> Option<Command> {
    let city = v.player().capital;
    let home = v.own_city(city)?;
    if let Some(minor) = qin_neighbor(sim, v) {
        if v.can_send_envoy(minor) {
            return Some(Command::Diplomacy(DiplomacyOrder::SendEnvoy {
                city_state: minor,
            }));
        }
        // First contact surveys the capital even if the Warrior only
        // met a patrol. Send Amani using that survey once Qin has a title.
        if v.has_met(minor)
            .then(|| sim.state().receives_suzerain_bonus(v.actor(), minor))
            == Some(false)
            && let Some(city) = v.player().discovered.iter_ones().find_map(|k| {
                let tile = v.player().remembered[k];
                (tile.owner() == Some(minor))
                    .then_some(tile.district_city)
                    .flatten()
            })
            && (v.player().can_appoint_governor(Amani) || v.can_assign_governor(Amani, city))
        {
            if !v.player().has_governor(Amani) {
                return Some(Command::Progression(PolicyOrder::AppointGovernor {
                    governor: Amani,
                }));
            }
            return Some(Command::Progression(PolicyOrder::AssignGovernor {
                governor: Amani,
                city,
            }));
        }
    } else if let Some((unit, u)) = v.owned_units().find(|(_, u)| u.kind == UnitKind::Warrior)
        && let Some(to) = v
            .iter_legal_step_moves(unit)
            .find(|q| q.index() == u.plot.index() + 1)
    {
        return Some(Command::Movement(MovementOrder::MoveUnit { unit, to }));
    }
    if v.player().has_tech(TechKind::Astrology)
        && !v.owns_wonder_in(city)
        && !matches!(home.active_order().map(|o| o.item), Some(Wonder { .. }))
    {
        if let Some(plot) = v
            .own_city(city)
            .into_iter()
            .flat_map(|c| {
                c6_sim::economy::wonder_plots(sim.state(), c, v.player(), WonderKind::Stonehenge)
            })
            .next()
        {
            let item = Wonder {
                kind: WonderKind::Stonehenge,
                plot,
            };
            assert_eq!(v.production_cost(city, item), Some(18_000));
            return Some(Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            }));
        }
        if let Some(plot) = v.city_radius(city).find(|&plot| {
            v.remembered_plot(plot)
                .is_some_and(|p| p.feature == Feature::Floodplains)
                && v.distance(home.plot, plot) == 2
                && v.is_visible(plot)
                    .then(|| {
                        c6_sim::economy::plot_purchase_cost(sim.state(), v.actor(), city, plot)
                    })
                    .flatten()
                    .is_some_and(|cost| cost <= v.player().gold)
        }) {
            return Some(Command::City(CityOrder::PurchasePlot { city, plot }));
        }
    }
    None
}

fn direct(sim: &Simulator, v: &PlayerView<'_>, rng: &mut Rng) -> Command {
    let city = v.player().capital;
    let rome = v.actor() == ROME;
    if let Some((settler, _)) = v
        .owned_units()
        .find(|(id, u)| u.kind == UnitKind::Settler && v.can_found_city(*id))
    {
        return Command::Unit(UnitOrder::FoundCity {
            settler,
            name: if rome { "Rome" } else { "Xi'an" }.into(),
        });
    }
    if !v.available_pantheons().is_empty() {
        let chosen = if rome {
            belief(v, "divine_spark")
        } else {
            BeliefId::FertilityRites
        };
        assert!(v.available_pantheons().contains(&chosen));
        return Command::Religion(ReligionOrder::FoundPantheon { belief: chosen });
    }
    let home = v.own_city(city).unwrap();
    let site = home
        .districts
        .iter()
        .filter_map(|&id| v.own_district(id))
        .find(|d| d.kind == DistrictKind::HolySite);
    if let Some((prophet, u)) = v
        .owned_units()
        .find(|(_, u)| u.kind == UnitKind::GreatProphet)
    {
        let destination = if rome {
            site.unwrap().plot
        } else {
            home.territory
                .iter()
                .copied()
                .find(|&p| {
                    v.remembered_plot(p)
                        .is_some_and(|p| p.wonder == WonderKind::Stonehenge)
                })
                .unwrap()
        };
        if u.plot != destination
            && !u.movement.is_zero()
            && !u.moved_into_zoc
            && v.spatial_queries(Default::default())
                .route(prophet, destination)
                .is_some_and(|route| {
                    route
                        .iter()
                        .any(|a| a.plot != u.plot && a.turn == 0 && a.can_stop)
                })
        {
            return Command::Movement(MovementOrder::MoveTo {
                unit: prophet,
                destination,
            });
        }
        if u.plot == destination && !u.movement.is_zero() && v.player().pantheon.is_some() {
            let (founder_belief, follower_belief) = if rome {
                (BeliefId::Tithe, BeliefId::WorkEthic)
            } else {
                (belief(v, "scripture"), BeliefId::ChoralMusic)
            };
            return Command::Religion(ReligionOrder::FoundReligion {
                prophet,
                founder_belief,
                follower_belief,
            });
        }
    }
    if !rome && let Some(cmd) = china(sim, v) {
        return cmd;
    }
    // Cover Stonehenge during construction so the Prophet can reach
    // it safely. Guard the Holy Site once the district is underway.
    let guard = site
        .map(|d| d.plot)
        .or_else(|| match home.active_order()?.item {
            Wonder { plot, .. } => Some(plot),
            _ => None,
        });
    if let Some(plot) = guard
        && let Some((unit, u)) = v
            .owned_units()
            .filter(|(_, u)| u.kind == UnitKind::Warrior)
            .min_by_key(|(_, u)| v.distance(u.plot, plot))
        && let Some(to) = v
            .iter_legal_step_moves(unit)
            .filter(|&p| v.distance(p, plot) < v.distance(u.plot, plot))
            .min_by_key(|&p| v.distance(p, plot))
    {
        return Command::Movement(MovementOrder::MoveUnit { unit, to });
    }
    if let Some(d) = site
        && d.pillaged
        && !home
            .active_order()
            .is_some_and(|o| o.item == RepairDistrict(d.id))
        && v.production_cost(city, RepairDistrict(d.id)).is_some()
    {
        return Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item: RepairDistrict(d.id),
        });
    }
    // A raider can interrupt construction without removing the district.
    // Once clear, the menu offers the reserved plot and its saved progress.
    if (rome || v.owns_wonder_in(city))
        && site.is_none_or(|d| !d.completed)
        && !matches!(home.active_order().map(|o| o.item), Some(District { kind, .. }) if kind == DistrictKind::HolySite)
        && let Some(item) = v
            .iter_producible_items(city)
            .filter(|x| matches!(x,District{kind,..} if *kind==DistrictKind::HolySite))
            .max_by_key(|&x| match x {
                District { kind, plot } => v.district_site_yields(kind, plot).unwrap().faith,
                _ => unreachable!(),
            })
    {
        return Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item,
        });
    }
    if let Some(ob) = v.iter_obligations().next() {
        match ob {
            Obligation::ChooseTech
                if v.iter_available_techs()
                    .collect::<Vec<_>>()
                    .contains(&TechKind::Astrology) =>
            {
                return Command::Progression(PolicyOrder::ChooseTech {
                    tech: TechKind::Astrology,
                });
            }
            Obligation::ChooseCivic => {
                if let Some(civic) = [
                    CivicKind::ForeignTrade,
                    CivicKind::Mysticism,
                    CivicKind::EarlyEmpire,
                ]
                .into_iter()
                .find(|c| v.iter_available_civics().collect::<Vec<_>>().contains(c))
                {
                    return Command::Progression(PolicyOrder::ChooseCivic { civic });
                }
            }
            Obligation::ChoosePolicies
                if [PolicyKind::Discipline, PolicyKind::GodKing]
                    .iter()
                    .all(|k| v.available_policies().contains(k)) =>
            {
                return Command::Progression(PolicyOrder::SetPolicies {
                    policies: vec![PolicyKind::Discipline, PolicyKind::GodKing],
                });
            }
            Obligation::ChooseProduction(city) => {
                let item = if !rome
                    && v.production_cost(city, Building(BuildingKind::Monument))
                        .is_some()
                {
                    Building(BuildingKind::Monument)
                } else if !rome
                    && v.production_cost(city, Building(BuildingKind::Shrine))
                        .is_some()
                {
                    Building(BuildingKind::Shrine)
                } else if rome && let Some(prayers) = v.iter_city_projects(city).find(
                    |x| matches!(x,Project(p) if v.rules().project(*p).key=="holy_site_prayers"),
                ) {
                    assert_eq!(
                        v.production_cost(city, prayers),
                        Some(100 * (25 + 350 * v.game_progress_percent() / 100))
                    );
                    prayers
                } else {
                    Unit(UnitKind::Warrior)
                };
                return Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item,
                });
            }
            _ => {}
        }
        return HeuristicPolicy::new().choose_command(v, rng);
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

#[test]
fn stonehenge_and_prayers_share_the_two_prophet_offers() {
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    check_opening(sim, Zanzibar);
}

#[test]
fn bologna_adds_a_prophet_point_for_the_shrine() {
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            minors: c6_sim::CityStateSelection {
                seats: &[Some(CityState::MohenjoDaro), Some(Bologna)],
                ..Default::default()
            },
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    check_opening(sim, Bologna);
}

fn check_opening(mut sim: Simulator, neighbor: CityState) {
    let mut rng = sim.state().rng().policy;
    let mut npc = NpcDriver::new();
    let first = sim.state().great_people().offer(Prophet).unwrap();
    assert_eq!(first.cost, 60);
    let mut second = None;
    let mut projects = 0;
    let mut suzerain = false;
    let mut shrine_bonus = None;
    let mut last = [0; 2];
    let mut visited = [0; 2];
    let mut roman_religion = false;
    let mut converted = false;
    let mut next_faith = None;
    let mut work_ethic = false;
    for _ in 0..6000 {
        let actor = sim.state().active_player();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        assert!(
            v.turn() < 80,
            "two-Prophet opening stalled: {projects} prayers, work ethic {work_ethic}, conversion {converted}, {neighbor:?} {suzerain}, points {last:?}"
        );
        if v.player().kind != PlayerKind::Major {
            sim.execute_decision(actor, npc.decide(&sim)).unwrap();
            continue;
        }
        let p = v.player();
        let id = actor.index();
        if visited[id] != v.turn() {
            visited[id] = v.turn();
            let earned = p.gp_earned[GP];
            if actor == ROME
                && let Some(expected) = next_faith.take()
            {
                assert_eq!(p.faith_precise(), expected);
                converted = true;
            }
            if p.has_civic(CivicKind::Mysticism) {
                let card = v
                    .rules()
                    .policies
                    .iter()
                    .find(|d| d.key == "revelation")
                    .unwrap();
                // Claiming a Prophet affects the expiry pass for slotted
                // cards. It does not revoke the Mysticism unlock.
                assert!(v.available_policies().contains(&card.kind));
            }
            if earned > 0 {
                let city = v.own_city(p.capital).unwrap();
                if actor == ROME {
                    // The Holy Site can start paying before Rome has the
                    // Faith to adopt Divine Spark. Its bonus starts on the
                    // first income step after the pantheon is chosen.
                    let mut expected = 1;
                    if let Some(pantheon) = p.pantheon {
                        assert_eq!(pantheon, belief(&v, "divine_spark"));
                        expected += 1;
                    }
                    if city.active_order().is_none() {
                        projects += 1;
                        expected += 10 + 70 * v.game_progress_percent() / 100;
                    }
                    assert_eq!(earned, expected * 100);
                    let d = city
                        .districts
                        .iter()
                        .filter_map(|&k| v.own_district(k))
                        .find(|d| d.kind == DistrictKind::HolySite)
                        .unwrap();
                    let output = v.own_district_yields(d.id).unwrap();
                    assert_eq!(output.faith, 100);
                    assert_eq!(output.production, if roman_religion { 100 } else { 0 });
                    work_ethic |= roman_religion;
                    if last[id] == 0 && !roman_religion {
                        let o = city.active_order().unwrap();
                        // On the first payment, overflow and base production
                        // both convert at floor(256*15/100) ticks per point.

                        let ticks = (i64::from(o.progress) * CENT + i64::from(o.fraction)) / TICK;
                        assert_eq!(
                            i64::from(city.project_yields_q8[ProjectYield::Faith as usize]),
                            ticks * 38 / 256
                        );
                    }
                } else if city.has_operating_building(BuildingKind::Shrine) {
                    let minor = qin_neighbor(&sim, &v).unwrap();
                    assert_eq!(
                        sim.state()
                            .players()
                            .get(minor)
                            .filter(|_| minor == actor || v.has_met(minor))
                            .and_then(|p| p.city_state),
                        Some(neighbor)
                    );
                    // Income precedes governor arrivals and city production.
                    // The Shrine and Amani first affect the next payment.
                    if let Some(active) = shrine_bonus {
                        assert_eq!(
                            earned,
                            if active && neighbor == Bologna {
                                300
                            } else {
                                200
                            }
                        );
                        suzerain |= active;
                    } else {
                        assert_eq!(earned, 100);
                    }
                    let active = v
                        .has_met(minor)
                        .then(|| sim.state().receives_suzerain_bonus(actor, minor))
                        .unwrap();
                    shrine_bonus = Some(active);
                    if neighbor == Zanzibar {
                        for key in ["cinnamon", "cloves"] {
                            let resource =
                                v.rules().resources.iter().find(|r| r.key == key).unwrap();
                            let supply = v.luxury_supply(resource.kind).unwrap();
                            assert_eq!(
                                (supply.available(), supply.imported),
                                (0, i32::from(active))
                            );
                        }
                    }
                }
            }
            let delta = last[id] + earned - p.gp_points[GP];
            if delta != 0 {
                assert_eq!((actor, delta), (ROME, 6000));
                assert!(second.is_some());
                assert!(sim.state().great_people().offer(Prophet).is_none());
            }
            last[id] = p.gp_points[GP];
        }
        npc.observe_major(&v);
        let cmd = direct(&sim, &v, &mut rng);
        if cmd == Command::EndTurn {
            npc.finish_major(&v);
        }
        let balance = p.faith_precise();
        if actor == ROME && roman_religion && !converted && matches!(cmd, Command::EndTurn) {
            // The just-completed Prayers payout joins the Holy Site's two
            // unused points in the next income step, outside city modifiers.
            let city_faith = v.city_yields(p.capital).faith;
            let ticks = v.income_and_production().0.faith;
            assert_eq!(
                (ticks - 256 * i64::from(p.gp_earned[GP] / 100)) * 100 / 256,
                i64::from(city_faith)
            );
            next_faith = Some(balance + ticks * TICK);
        }
        if let Command::Religion(ReligionOrder::FoundReligion {
            prophet,
            founder_belief,
            ..
        }) = cmd
            && actor == QIN
        {
            // Fork only the belief selection, leaving the map, production
            // and populace intact. The prospective buildings must change.
            let mut branch = Simulator::from_snapshot(sim.snapshot());
            let individual = branch.state().great_people().individual(prophet).unwrap();
            let mut commit = |order| {
                branch.execute(actor, Command::Religion(order)).unwrap();
                let bytes = bincode::serialize(branch.state()).unwrap();
                branch = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
                branch.snapshot()
            };
            let pending = commit(ReligionOrder::ActivateProphet { prophet });
            let owner = pending.players().get(actor).unwrap();
            assert_eq!(owner.religion_progress.prophet, Some(individual));
            assert_eq!(owner.religion_progress.unspent_beliefs, 2);
            assert!(owner.religion.is_none());
            assert!(pending.units().get(prophet).is_none());
            let defined = commit(ReligionOrder::DefineReligion {
                kind: c6_rules::ReligionKind::Confucianism,
                custom_name: None,
            });
            let faith = defined.players().get(actor).unwrap().religion.unwrap();
            assert_eq!(
                defined.cities().get(p.capital).unwrap().majority_religion(),
                Some(faith)
            );
            assert_eq!(defined.religions().get(faith).unwrap().belief_count(), 0);
            let follower = belief(&v, "feed_the_world");
            commit(ReligionOrder::AddBelief { belief: follower });
            commit(ReligionOrder::AddBelief {
                belief: founder_belief,
            });
            let branch_view = PlayerView::from_simulator(&branch, actor).unwrap();
            assert_eq!(
                branch
                    .state()
                    .religions()
                    .get(faith)
                    .unwrap()
                    .belief_count(),
                2
            );
            for b in [BuildingKind::Shrine, BuildingKind::Temple] {
                let y = branch_view.building_output(p.capital, b).unwrap();
                assert_eq!((y.food, y.culture), (300, 0));
            }
        }
        sim.execute(actor, cmd.clone()).unwrap();
        if second.is_none() && sim.state().great_people().received(QIN, Prophet) {
            reload(&mut sim, &mut npc, &mut rng);
            let offer = sim.state().great_people().offer(Prophet).unwrap();
            assert_ne!(offer.person, first.person);
            assert_eq!(offer.cost, 60);
            second = Some(offer.person);
            for who in [ROME, QIN] {
                let view = PlayerView::from_simulator(&sim, who).unwrap();
                assert!(!Order::Recruit(first.person).cost(sim.state(), who).is_ok());
                let choice =
                    c6_sim::progression::great_people::quote(sim.state(), who, Prophet).unwrap();
                let missing = 60 - view.player().gp_points[GP] / 100;
                assert_eq!(
                    choice.faith_cost,
                    (who == ROME).then_some(150 + 10 * missing)
                );
                assert_eq!(
                    choice.gold_cost,
                    (who == ROME).then_some(200 + 15 * missing)
                );
            }
        }
        let end = matches!(cmd, Command::EndTurn);
        if let Command::Religion(order) = cmd {
            reload(&mut sim, &mut npc, &mut rng);
            let v = PlayerView::from_simulator(&sim, actor).unwrap();
            let p = v.player();
            assert!(p.active_policies.contains(&PolicyKind::GodKing));
            assert!(
                sim.validate(actor, &Command::Religion(order.clone()))
                    .is_err()
            );
            match order {
                ReligionOrder::FoundPantheon { belief } => {
                    assert_eq!(p.pantheon, Some(belief));
                    assert_eq!(p.faith_precise(), balance - 2500 * CENT);
                    if actor == QIN {
                        assert_eq!(p.unit_built_count(UnitKind::Builder), 1);
                    }
                }
                ReligionOrder::FoundReligion { prophet, .. } => {
                    assert!(v.own_unit(prophet).is_none());
                    let faith = p.religion.unwrap();
                    let city = v.own_city(p.capital).unwrap();
                    assert_eq!(city.majority_religion(), Some(faith));
                    assert_eq!(
                        city.pressure_q8(faith),
                        200 * 256 * i32::from(city.population)
                    );
                    if actor == ROME {
                        roman_religion = true;
                    } else {
                        assert_eq!(
                            sim.state().wonder_city(WonderKind::Stonehenge),
                            Some(city.id)
                        );
                        assert!(!city.has_building(BuildingKind::Shrine));
                        // Choral Music adds the building's base Faith as
                        // Culture. Each preview rounds its own Q8 amount
                        // after amenities and the Prince computer seat's
                        // +8% to both Faith and Culture.
                        assert_eq!(p.computer_difficulty(), Some(c6_rules::Difficulty::Prince));
                        let net = v.city_net_amenities(city.id).unwrap();
                        let percent = 8 + c6_sim::economy::amenity_modifiers(net).1;
                        for (building, base) in
                            [(BuildingKind::Shrine, 2), (BuildingKind::Temple, 4)]
                        {
                            let y = v.building_output(city.id, building).unwrap();
                            let ticks = base * 256;
                            let expected = (ticks + ticks * percent / 100) * 100 / 256;
                            assert_eq!((y.culture, y.faith), (expected, expected));
                        }
                    }
                }
                _ => unreachable!(),
            }
        }
        if work_ethic && converted && suzerain && actor == ROME && end {
            assert!(projects >= 2);
            let q = PlayerView::from_simulator(&sim, QIN).unwrap();
            assert_eq!(q.player().unit_built_count(UnitKind::Builder), 1);
            assert!(q.player().religion.is_some());
            return;
        }
    }
    panic!("opening did not finish");
}

// The two capitals are the scripted scenario objectives. As in the conquest
// campaign, the destination can be in fog. MoveTo discovers the actual path.
fn mission(
    sim: &Simulator,
    v: &PlayerView<'_>,
    target: &c6_sim::state::City,
    tried: &mut Vec<c6_core::PlotId>,
) -> Option<Command> {
    let p = v.player();
    let kind = UnitKind::Missionary;
    // Reinforce the Holy Site and clear raiders before sending out missionaries.
    let warrior = UnitKind::Warrior;
    let site = v
        .own_city(p.capital)?
        .districts
        .iter()
        .filter_map(|&id| v.own_district(id))
        .find(|d| d.kind == DistrictKind::HolySite)?
        .plot;
    let mut guards = 0;
    for (attacker, u) in v
        .owned_units()
        .filter(|(_, u)| u.kind == warrior && v.distance(u.plot, site) <= 2)
    {
        guards += 1;
        if let Some(a) = v
            .iter_legal_attacks(attacker)
            .filter(|a| a.forecast.attacker_damage < i32::from(u.hp))
            .min_by_key(|a| (v.distance(a.target_plot, site), a.target_hp))
        {
            return Some(Command::Combat(CombatOrder::Attack {
                attacker,
                mode: a.mode,
                plot: a.target_plot,
            }));
        }
    }
    let item = Unit(warrior);
    if guards < 2
        && v.purchase_cost(p.capital, item, c6_sim::economy::Currency::Gold)
            .is_some_and(|price| price <= p.gold)
    {
        return Some(Command::City(CityOrder::Purchase {
            currency: c6_sim::economy::Currency::Gold,
            city: p.capital,
            item,
        }));
    }
    if let Some((unit, u)) = v.owned_units().find(|(_, u)| u.kind == kind) {
        if u.movement.is_zero() || u.moved_into_zoc {
            return None;
        }
        if c6_sim::progression::religion::forecast_spread(sim.state(), v.actor(), unit)
            .is_some_and(|f| f.city == target.id)
        {
            return Some(Command::Religion(ReligionOrder::SpreadReligion { unit }));
        }
        // Cross the isthmus eastward, away from the raiders on the west
        // coast. Once across, try the approaches to Rome in distance order.
        let map = sim.state().board().geometry();
        let destination = match map.coord(u.plot).x {
            ..17 => map.plot_at(18, 12)?,
            17..24 => map.plot_at(26, 12)?,
            _ => v
                .neighbors(target.plot)
                .into_iter()
                .filter(|q| !tried.contains(q))
                .min_by_key(|&q| v.distance(q, u.plot))?,
        };
        if tried.contains(&destination) {
            return None;
        }
        tried.push(destination);
        return Some(Command::Movement(MovementOrder::MoveTo {
            unit,
            destination,
        }));
    }
    let shrine = RepairBuilding(BuildingKind::Shrine);
    if v.production_cost(p.capital, shrine).is_some()
        && !v
            .own_city(p.capital)?
            .active_order()
            .is_some_and(|o| o.item == shrine)
    {
        return Some(Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city: p.capital,
            item: shrine,
        }));
    }
    let price = v.purchase_cost(
        p.capital,
        c6_sim::state::ProductionItem::Unit(kind),
        c6_sim::economy::Currency::Faith,
    )?;
    assert_eq!(
        price,
        (150 + 12 * i64::from(p.unit_built_count(kind))) / 5 * 500
    );
    (p.faith >= price).then_some(Command::City(CityOrder::Purchase {
        currency: c6_sim::economy::Currency::Faith,
        city: p.capital,
        item: c6_sim::state::ProductionItem::Unit(kind),
    }))
}

fn spread_at_rome(sim: &mut Simulator, unit: c6_core::UnitId, war: bool) -> bool {
    use c6_sim::state::{MomentKey, VictoryKind};
    let s = sim.state();
    let v = PlayerView::from_simulator(sim, QIN).unwrap();
    let forecast = c6_sim::progression::religion::forecast_spread(sim.state(), QIN, unit).unwrap();
    let u = v.own_unit(unit).unwrap();
    let charges = u.charges;
    let rome = s.players().get(ROME).unwrap();
    let roman = rome.religion.unwrap();
    let faith = v.player().religion.unwrap();
    let target = s.cities().get(rome.capital).unwrap();
    let plot = target.plot;
    assert_eq!(forecast.city, rome.capital);
    assert_eq!(forecast.religion, faith);
    assert_eq!(v.distance(u.plot, plot), 1);
    assert_eq!(s.board().owner(u.plot), Some(ROME));
    assert_eq!(s.is_at_war(ROME, QIN), war);
    assert!(!s.diplomacy().has_open_borders(ROME, QIN));
    let turn = v.turn();
    let pressure =
        target.pressure_q8(faith) + (200 - i32::from(c6_sim::state::Unit::MAX_HP - u.hp)) * 256;
    let retained = target.pressure_q8(roman) * 90 / 100;
    let atheist = target.pressure_q8(c6_core::ReligionId::NONE);
    let won = forecast.majority == Some(faith);
    let order = Command::Religion(ReligionOrder::SpreadReligion { unit });
    finish::replay(sim, order.clone());
    let s = sim.state();
    let city = s.cities().get(forecast.city).unwrap();
    assert_eq!(city.owner, ROME);
    assert_eq!(city.pressure_q8(faith), pressure);
    assert_eq!(city.pressure_q8(roman), retained);
    assert_eq!(city.pressure_q8(c6_core::ReligionId::NONE), atheist);
    assert_eq!(city.followers(faith), forecast.followers);
    assert_eq!(city.majority_religion(), forecast.majority);
    assert_eq!(s.players().get(ROME).unwrap().religion, Some(roman));
    assert_eq!(s.religions().get(roman).unwrap().holy_city, city.id);
    assert_eq!(
        s.units()
            .get(unit)
            .map(|u| (u.charges, u.movement.is_zero())),
        (charges > 1).then_some((charges - 1, true))
    );
    assert!(sim.validate(QIN, &order).is_err());
    assert!(s.pending_victory().is_none());
    assert_eq!(
        s.victory().map(|v| (v.winner, v.kind, v.turn)),
        won.then_some((QIN, VictoryKind::Religion, turn))
    );

    if won {
        finish::check(sim, QIN, VictoryKind::Religion, turn, None);
        assert_eq!(
            s.diplomacy().get(ROME, QIN).history.converted_on,
            Some(turn)
        );
        assert!(s.diplomacy().get(QIN, ROME).history.converted_on.is_none());
        assert!(
            s.history()
                .contains(&(QIN, MomentKey::HolyCityConversion(roman)))
        );
        assert_eq!(
            s.history()
                .contains(&(QIN, MomentKey::WartimeConversion(plot))),
            war
        );
        assert!(sim.validate(QIN, &Command::EndTurn).is_err());
    }
    won
}

#[test]
fn qin_converts_rome() {
    let mut sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut rng = sim.state().rng().policy;
    let mut npc = NpcDriver::new();
    let mut tried = Vec::new();
    let mut passive = false;
    let mut bought = false;
    let mut spreads = 0;
    for _ in 0..8000 {
        let s = sim.state();
        let actor = s.active_player();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let p = v.player();
        if p.kind != PlayerKind::Major {
            sim.execute_decision(actor, npc.decide(&sim)).unwrap();
            continue;
        }
        let rome = s.players().get(ROME).unwrap();
        let qin = s.players().get(QIN).unwrap();
        npc.observe_major(&v);
        // Research embarkation so MoveTo can use coastal detours when
        // raiders block the land route.
        let cmd = if actor == QIN
            && matches!(v.iter_obligations().next(), Some(Obligation::ChooseTech))
            && v.iter_available_techs()
                .collect::<Vec<_>>()
                .contains(&TechKind::Shipbuilding)
        {
            Some(Command::Progression(PolicyOrder::ChooseTech {
                tech: TechKind::Shipbuilding,
            }))
        } else if actor == QIN && p.religion.is_some() && rome.religion.is_some() {
            mission(&sim, &v, s.cities().get(rome.capital).unwrap(), &mut tried)
        } else {
            None
        }
        .unwrap_or_else(|| direct(&sim, &v, &mut rng));
        if cmd == Command::EndTurn {
            npc.finish_major(&v);
        }
        match cmd {
            Command::City(CityOrder::Purchase {
                currency: c6_sim::economy::Currency::Faith,
                city,
                item: c6_sim::state::ProductionItem::Unit(unit),
            }) => {
                let balance = p.faith_precise();
                let cost = v
                    .purchase_cost(
                        city,
                        c6_sim::state::ProductionItem::Unit(unit),
                        c6_sim::economy::Currency::Faith,
                    )
                    .unwrap();
                let site = v
                    .own_city(city)
                    .unwrap()
                    .districts
                    .iter()
                    .filter_map(|&id| v.own_district(id))
                    .find(|d| d.kind == DistrictKind::HolySite)
                    .unwrap()
                    .plot;
                sim.execute(QIN, cmd).unwrap();
                reload(&mut sim, &mut npc, &mut rng);
                let v = PlayerView::from_simulator(&sim, QIN).unwrap();
                let (id, u) = v.owned_units().find(|(_, u)| u.kind == unit).unwrap();
                assert_eq!(v.player().faith_precise(), balance - cost * CENT);
                assert_eq!(
                    (u.plot, u.charges, u.religion),
                    (site, 3, v.player().religion)
                );
                assert!(u.movement.is_zero());
                assert_eq!(u.movement_start, c6_core::MovementPoints::from_whole(4));
                assert!(v.iter_legal_step_moves(id).next().is_none());
                bought = true;
            }
            Command::Religion(ReligionOrder::SpreadReligion { unit }) => {
                spreads += 1;
                if c6_sim::progression::religion::forecast_spread(sim.state(), QIN, unit)
                    .unwrap()
                    .majority
                    == p.religion
                {
                    reload(&mut sim, &mut npc, &mut rng);
                    let mut branch = Simulator::from_snapshot(sim.snapshot());
                    branch
                        .execute(
                            QIN,
                            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: ROME }),
                        )
                        .unwrap();
                    assert_eq!(branch.state().diplomacy().get(QIN, ROME).grievances, 150);
                    assert!(spread_at_rome(&mut branch, unit, true));
                }
                if spread_at_rome(&mut sim, unit, false) {
                    assert!(passive && bought && spreads > 1);
                    reload(&mut sim, &mut npc, &mut rng);
                    assert_eq!(sim.state().victory().unwrap().winner, QIN);
                    return;
                }
            }
            Command::EndTurn if actor == ROME && !passive && qin.religion.is_some() => {
                // First turn of Scripture. Xi'an is holy and sends 4 * 125%
                // to Zanzibar during Qin's opening, even without a Holy Site.
                let q = PlayerView::from_simulator(&sim, QIN).unwrap();
                let city = s
                    .players()
                    .get(qin_neighbor(&sim, &q).unwrap())
                    .unwrap()
                    .capital;
                let faith = qin.religion.unwrap();
                let before = s.cities().get(city).unwrap().pressure_q8(faith);
                sim.execute(ROME, cmd).unwrap();
                assert_eq!(
                    sim.state().cities().get(city).unwrap().pressure_q8(faith),
                    before + 5 * 256
                );
                passive = true;
            }
            _ => {
                if matches!(cmd, Command::EndTurn) {
                    tried.clear();
                }
                sim.execute(actor, cmd.clone())
                    .unwrap_or_else(|e| panic!("{actor:?} {cmd:?} {e:?}"));
            }
        }
    }
    panic!("conversion campaign stalled");
}

#[path = "duel_prophets/score_campaign.rs"]
mod score_campaign;

#[path = "support/drive.rs"]
mod offline;
