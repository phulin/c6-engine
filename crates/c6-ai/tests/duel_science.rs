//! A scripted Science campaign on the README Duel with live production,
//! unit orders and randomized Future tech prerequisites.
use c6_ai::{HeuristicPolicy, MatchSnapshot, NpcDriver, Policy};
use c6_core::{PlayerId, PlotId};
use c6_rules::Leader;
use c6_sim::GameEvent;
use c6_sim::{
    CityOrder, Command, MovementOrder, Obligation, ProgressionOrder, Simulator, UnitOrder,
};
use c6_state::ProductionItem::*;
use c6_state::{Phase, VictoryKind};
use c6_view::PlayerView;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);
#[test]
fn trajan_reaches_another_star_from_the_ancient_start() {
    let mut sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let mut rng = sim.state().rng().policy;
    let mut npc = NpcDriver::new();
    let mut policy = [HeuristicPolicy::new(), HeuristicPolicy::new()];
    let mut acted = vec![];
    let (_, i) = c6_rules::stock_rules();
    let missions = [
        i.earth_satellite,
        i.moon_landing,
        i.mars_colony,
        i.exoplanet,
    ];
    let mut launches = vec![];
    let mut port = None;
    let mut distance = 0u16;
    let mut accelerated = false;
    let mut restart = false;
    assert_eq!(sim.state().victory_options(), Default::default());
    assert_eq!(sim.state().end_turn(), Some(501));
    for _ in 0..50_000 {
        let s = sim.state();
        if s.victory().is_some() {
            break;
        }
        let a = s.active_player();
        let v = PlayerView::from_simulator(&sim, a).unwrap();
        let cmd = if a != ROME && a != QIN {
            npc.choose_from_simulator(&sim, &mut rng)
        } else {
            let cmd = orders(&sim, &v, &mut acted).unwrap_or_else(|| {
                if v.iter_obligations().next().is_some() {
                    policy[a.index()].choose_command(&v, &mut rng)
                } else {
                    Command::EndTurn
                }
            });
            if cmd == Command::EndTurn {
                acted.clear()
            }
            cmd
        };
        let before = s.players().get(ROME).unwrap().space;
        let turn = s.turn();
        if let Command::City(CityOrder::SetProduction { city, item }) = cmd {
            let cost = match item {
                District { kind, .. } if kind == i.spaceport => {
                    assert!(v.player().has_tech(i.rocketry));
                    Some(1800)
                }
                Project(k) if v.rules().project(k).space.is_some() => {
                    let project = v.rules().project(k);
                    assert_eq!(port, Some(city));
                    assert_eq!(project.district, i.spaceport);
                    assert!(v.player().has_tech(project.prereq_tech.unwrap()));
                    if launches.len() < 4 {
                        assert_eq!(k, missions[launches.len()]);
                    }
                    Some([900, 1500, 1800, 2100, 600][launches.len().min(4)])
                }
                _ => None,
            };
            if let Some(expected) = cost {
                assert_eq!(a, ROME);
                assert_eq!(v.production_cost(city, item), Some(expected * 100));
            }
        }
        let result = sim
            .execute(a, cmd.clone())
            .unwrap_or_else(|e| panic!("{turn} {a:?} {cmd:?} {e:?}"));
        let state = sim.state();
        let rome = state.players().get(ROME).unwrap();
        for event in result.events {
            match event {
                GameEvent::ProductionCompleted {
                    city,
                    item: District { kind, .. },
                } if kind == i.spaceport => {
                    assert_eq!(city, rome.capital);
                    assert!(port.replace(city).is_none());
                    println!("Spaceport on turn {}", state.turn());
                }
                GameEvent::ProductionCompleted {
                    city,
                    item: Project(k),
                } if sim.rules().project(k).space.is_some() => {
                    assert_eq!(port, Some(city));
                    assert_eq!(state.cities().get(city).unwrap().owner, ROME);
                    println!("{} on turn {}", sim.rules().project(k).name, state.turn());
                    if launches.len() < 4 {
                        assert_eq!(missions[launches.len()], k);
                        launches.push(k);
                        assert_eq!(rome.space.space_stage as usize, launches.len());
                        assert_eq!(rome.space.expedition_distance, 0);
                        if k == i.earth_satellite {
                            assert_eq!(
                                rome.discovered.count_ones() as usize,
                                state.board().plot_count()
                            )
                        }
                    } else {
                        assert!(k == i.terrestrial_laser || k == i.lagrange_laser)
                    }
                }
                GameEvent::ExpeditionAdvanced {
                    player,
                    distance: now,
                    speed,
                } => {
                    assert_eq!(player, ROME);
                    assert_eq!(before.space_stage, 4);
                    assert_eq!(distance, before.expedition_distance);
                    distance += speed;
                    assert_eq!(distance, now);
                    accelerated |= speed > 1;
                    assert_eq!(
                        state.victory().is_some(),
                        distance >= 50,
                        "turn {}: {:?} after {distance} light-years",
                        state.turn(),
                        state.victory()
                    );
                }
                _ => {}
            }
        }
        assert_eq!(rome.space.expedition_distance, distance);
        if !restart && rome.space.space_stage == 4 {
            let snapshot = MatchSnapshot {
                state: sim.snapshot(),
                npc_ai: npc.state().clone(),
                policy_rng: rng,
            };
            let bytes = bincode::serialize(&snapshot).unwrap();
            let saved: MatchSnapshot = bincode::deserialize(&bytes).unwrap();
            assert!(saved == snapshot);
            npc = NpcDriver::from_state(saved.npc_ai);
            rng = saved.policy_rng;
            let restored = Simulator::from_snapshot(saved.state);
            assert!(restored.state() == state);
            sim = restored;
            sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
            restart = true;
        }
    }
    let s = sim.state();
    let victory = s.victory().expect("command budget exhausted");
    println!("{victory:?} after {distance} light-years");
    assert_eq!(s.phase(), Phase::Finished);
    assert_eq!(
        (victory.kind, victory.winner, victory.turn),
        (VictoryKind::Science, ROME, s.turn())
    );
    assert!(victory.turn <= 500);
    assert!(s.players().get(QIN).unwrap().alive);
    assert_eq!(launches, missions);
    assert!(restart && distance >= 50);
    assert!(accelerated);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

// Waypoints radiate west and north from the Roman start on this 44-wide map.
const SITES: [(u32, u32); 10] = [
    (33, 16),
    (29, 16),
    (37, 12),
    (29, 12),
    (25, 17),
    (25, 12),
    (34, 8),
    (22, 20),
    (21, 16),
    (21, 11),
];

fn orders(sim: &Simulator, v: &PlayerView, acted: &mut Vec<c6_core::UnitId>) -> Option<Command> {
    use ProgressionOrder::*;
    let a = v.actor();
    let p = v.player();
    let i = v.stock_ids();
    let r = v.rules();
    let valid = |c: &Command| sim.validate(a, c).is_ok();
    let rome = a == ROME;
    let capital = p.capital;
    let society = rome
        && v.owned_cities().any(|(_, c)| {
            c.buildings
                .iter_ones()
                .any(|n| r.buildings[n].key == "gov_science")
        });
    let launch_site = v
        .own_city(capital)
        .and_then(|c| {
            c.districts
                .iter()
                .filter_map(|&id| sim.state().districts().get(id))
                .find(|d| d.kind == i.spaceport && d.completed)
        })
        .map(|d| d.plot);
    if let Some(ob) = v.iter_obligations().next() {
        return match ob {
            Obligation::ChooseTech => science(v),
            Obligation::ChooseCivic => culture(v),
            Obligation::ChooseProduction(city) => production(
                v,
                city,
                society && launch_site.is_some() && p.space.space_stage >= 2,
            ),
            Obligation::ConsiderGovernment => {
                [i.communism, i.merchant_republic, i.classical_republic]
                    .into_iter()
                    .take_while(|&g| g != p.government)
                    .map(|government| Command::Progression(SetGovernment { government }))
                    .find(valid)
            }
            Obligation::Vote(issue) => {
                use c6_state::congress::*;
                let targets = v.congress_targets(issue);
                // Cast opposing votes on ordinary proposals and reduce the diplomatic leader’s points.
                let leader = [ROME, QIN].into_iter().max_by_key(|&id| {
                    sim.state()
                        .players()
                        .get(id)
                        .unwrap()
                        .diplomatic_victory_points
                })?;
                let target = if issue == Issue::DiplomaticVictory
                    && targets.contains(&Target::Player(leader))
                {
                    Target::Player(leader)
                } else if rome {
                    targets[0]
                } else {
                    *targets.last()?
                };
                Some(Command::Vote(Vote {
                    choice: Resolution {
                        target,
                        support: issue != Issue::DiplomaticVictory && rome,
                    },
                    votes: if a != leader && p.diplomatic_favor >= 10 {
                        2
                    } else {
                        1
                    },
                }))
            }
            Obligation::ChoosePolicies => Some(cards(v)),
            _ => None,
        };
    }
    if rome && launch_site.is_some() {
        // New research can unlock a launch mid-grant. Switch immediately
        // and let the other campuses keep working on the next unlock.
        if v.own_city(capital)?
            .queue
            .first()
            .is_some_and(|o| matches!(o.item, Project(k) if r.project(k).space.is_none()))
            && let Some(item) = v
                .producible_items(capital)
                .into_iter()
                .find(|item| matches!(item, Project(k) if r.project(*k).space.is_some()))
        {
            return Some(Command::City(CityOrder::SetProduction {
                city: capital,
                item,
            }));
        }
        for (city, c) in v.owned_cities() {
            let focus = c6_state::CitizenFocus::Science;
            if city != capital && c.citizen_focus != focus && c.has_building(i.university) {
                return Some(Command::City(CityOrder::SetCitizenFocus { city, focus }));
            }
        }
    }
    if p.policy_unlocked_this_turn && p.last_policy_change != Some(v.turn()) && !p.cities.is_empty()
    {
        let cmd = cards(v);
        if let Command::Progression(SetPolicies { policies }) = &cmd
            && policies.iter().any(|k| !p.active_policies.contains(k))
            && valid(&cmd)
        {
            return Some(cmd);
        }
    }
    if p.envoys_available > 0 {
        // Rome competes for Great Scientists. Qin needs fresh water for growth.
        let patron = if rome {
            c6_rules::CityState::Bologna
        } else {
            c6_rules::CityState::MohenjoDaro
        };
        for (city_state, _, _) in v.iter_known_players() {
            if v.city_state(city_state) == Some(patron) && v.can_send_envoy(city_state) {
                return Some(Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy {
                    city_state,
                }));
            }
        }
    }
    if p.governor_titles > 0 && !p.cities.is_empty() {
        use c6_rules::{
            GovernorKind::{Magnus, Pingala},
            GovernorPromotion::*,
        };
        if p.governor_assignments[Pingala as usize].is_none() {
            let c = Command::Progression(AssignGovernor {
                governor: Pingala,
                city: capital,
            });
            if valid(&c) {
                return Some(c);
            }
        }
        if let Some(c) = [Researcher, Connoisseur]
            .into_iter()
            .map(|promotion| Command::Progression(PromoteGovernor { promotion }))
            .find(valid)
        {
            return Some(c);
        }
        // Keep the first expansion growing while it trains settlers, then
        // supply food to the launch city along its domestic trade route.
        if rome
            && let Some(&city) = p.cities.get(1)
            && p.governor_assignments[Magnus as usize].is_none()
            && v.can_assign_governor(Magnus, city)
        {
            return Some(Command::Progression(AssignGovernor {
                governor: Magnus,
                city,
            }));
        }
        if let Some(c) = [Provision, SurplusLogistics, Grants, SpaceInitiative]
            .into_iter()
            .map(|promotion| Command::Progression(PromoteGovernor { promotion }))
            .find(valid)
        {
            return Some(c);
        }
    }
    for (city, _) in v.owned_cities() {
        if let Some(target) = v.iter_legal_city_strikes(city).next() {
            return Some(Command::Combat(c6_sim::CombatOrder::CityStrike {
                city,
                target,
            }));
        }
    }
    if let Some(cmd) = units(
        sim,
        v,
        acted,
        launch_site.filter(|_| society && p.space.space_stage >= 2),
    ) {
        return Some(cmd);
    }
    if rome && p.gold > 10000 {
        for (city, c) in v.owned_cities() {
            for item in [
                Unit(i.trader),
                Building(i.library),
                Building(i.university),
                Building(i.research_lab),
                Unit(i.builder),
            ] {
                if item == Unit(i.trader) && (city != capital || p.cities.len() < 2) {
                    continue;
                }
                if item == Unit(i.builder)
                    && (v
                        .owned_units()
                        .any(|(_, u)| u.kind == i.builder && v.distance(u.plot, c.plot) < 4)
                        || !v.worker_plots(city).into_iter().any(|q| {
                            sim.state().board().improvement(q).is_none()
                                && !v.worker_improvements_at(q).is_empty()
                        }))
                {
                    continue;
                }
                let cmd = Command::City(CityOrder::PurchaseGold { city, item });
                if valid(&cmd) {
                    return Some(cmd);
                }
            }
        }
    }
    None
}

fn cards(v: &PlayerView) -> Command {
    let keys = [
        "international_space_agency",
        "integrated_space_cell",
        "triangular_trade",
        "ecommerce",
        "five_year_plan",
        "natural_philosophy",
        "rationalism",
        "collectivization",
        "public_works",
        "serfdom",
        "urban_planning",
        "colonization",
        "charismatic_leader",
        "conscription",
        "discipline",
    ];
    let mut available = v.available_policies();
    available.sort_by_key(|&k| {
        keys.iter()
            .position(|&x| v.rules().policy(k).key == x)
            .unwrap_or(100)
    });
    let mut slots = v.policy_slots();
    let mut policies = vec![];
    for &k in &available {
        let n = v.rules().policy(k).slot as usize;
        if n < 3 && slots[n] > 0 {
            policies.push(k);
            slots[n] -= 1
        }
    }
    for k in available {
        if slots[3] > 0 && !policies.contains(&k) {
            policies.push(k);
            slots[3] -= 1
        }
    }
    Command::Progression(ProgressionOrder::SetPolicies { policies })
}

// Rome builds the Spaceport. Its neighbors supply settlers, traders and
// Royal Society builders while archers defend the first three cities.
fn production(v: &PlayerView, city: c6_core::CityId, builders: bool) -> Option<Command> {
    let p = v.player();
    let i = v.stock_ids();
    let r = v.rules();
    let rome = v.actor() == ROME;
    let capital = p.capital;
    let opts = v.producible_items(city);
    let town = v.own_city(city)?;
    let fund_research = rome && city != capital && town.has_building(i.market);
    let count = p.cities.len()
        + v.owned_units().filter(|(_, u)| u.kind == i.settler).count()
        + v.owned_cities()
            .filter(|(_, c)| c.queue.first().is_some_and(|x| x.item == Unit(i.settler)))
            .count();
    // Hold the settlement corridor even after the original escorts fall.
    let needs_guard = rome
        && p.cities.iter().take(3).any(|&id| id == city)
        && !v.owned_units().any(|(_, u)| {
            r.unit(u.kind).class == c6_rules::UnitClass::Ranged
                && v.distance(u.plot, town.plot) <= 1
        });
    let score = |&item: &c6_state::ProductionItem| match item {
        Project(k) if r.project(k).space.is_some() && rome => 1000,
        District { kind, .. } if kind == i.spaceport && rome && city == capital => 990,
        // Use Oxford's two free advances before committing to the space race.
        Wonder { kind, .. } if rome && r.wonder(kind).key == "oxford_university" => 870,
        RepairDistrict(_) | RepairBuilding(_) => 950,
        Unit(k) if k == i.warrior && rome && p.unit_built_count(k) < 3 => 925,
        Unit(k) if needs_guard && k == i.archer => 910,
        Unit(k) if needs_guard && k == i.slinger => 900,
        // Protect the capital's Campus while the other cities expand.
        Building(k) if rome && k == i.ancient_walls => 805,
        Unit(k)
            if k == i.settler
                && rome
                && count < SITES.len()
                && (count < 3 || town.population >= 4 || p.cities.get(1) == Some(&city))
                && !p.has_tech(r.building(i.factory).prereq_tech.unwrap())
                && (city == capital) == (count < 3) =>
        {
            if count < 3 {
                940
            } else if count < 7 {
                815
            } else {
                770
            }
        }
        District { kind, .. }
            if kind == i.government_plaza && rome && p.cities.get(1) == Some(&city) =>
        {
            840
        }
        Building(k)
            if matches!(
                r.building(k).key.as_str(),
                "gov_wide" | "gov_citystates" | "gov_science"
            ) =>
        {
            845
        }
        Unit(k) if k == i.trader && city == capital && p.cities.len() >= 2 => 855,
        Building(k) if k == i.monument => 920,
        Building(k) if rome && k == i.granary && city != capital && town.population < 4 => 825,
        District { kind, plot } if kind == i.campus => {
            850 + v.district_site_yields(kind, plot).unwrap().science / 100
        }
        Building(k) if [i.library, i.university, i.research_lab].contains(&k) => 840,
        Building(k) if [i.granary, i.water_mill, i.ancient_walls].contains(&k) => 760,
        District { kind, plot } if kind == i.industrial_zone => {
            700 + v.district_site_yields(kind, plot).unwrap().production / 100
        }
        Building(k)
            if [i.workshop, i.factory, i.coal_plant].contains(&k)
                && (city == capital || k == i.workshop) =>
        {
            690
        }
        // Every new lab needs upkeep. Secure a trade slot and domestic
        // production for Rome before starting expensive lab construction.
        District { kind, .. }
            if kind == i.commercial_hub
                && city != capital
                && rome
                && town.has_building(i.library) =>
        {
            841
        }
        Building(k) if k == i.market && rome => 842,
        District { kind, .. } if kind == i.commercial_hub && city != capital => 775,
        Unit(k)
            if k == i.builder
                && city != capital
                && builders
                && v.owned_units().filter(|(_, u)| u.kind == k).count() < 7 =>
        {
            799
        }
        Building(k) if r.building(k).key == "stock_exchange" => 739,
        Building(k) if [i.market, i.bank].contains(&k) => 810,
        // Put the satellite cities on research after they have a Market.
        // Reserve the capital for the industrial buildings and space missions.
        Project(k) if r.project(k).key == "campus_research_grants" => {
            if fund_research {
                745
            } else {
                500
            }
        }
        Unit(k) if k == i.builder => 100,
        _ => 0,
    };
    let item = opts.into_iter().max_by_key(score)?;
    Some(Command::City(CityOrder::SetProduction { city, item }))
}

fn units(
    sim: &Simulator,
    v: &PlayerView,
    acted: &mut Vec<c6_core::UnitId>,
    launch_site: Option<PlotId>,
) -> Option<Command> {
    let i = v.stock_ids();
    let r = v.rules();
    let rome = v.actor() == ROME;
    let valid = |c: &Command| sim.validate(v.actor(), c).is_ok();
    for (unit, u) in v.owned_units() {
        if u.movement.is_zero() || acted.contains(&unit) {
            continue;
        }
        acted.push(unit);
        if u.kind == i.trader
            && let Some(origin) = v.idle_trader_origin(unit)
        {
            // Prefer domestic routes that help the capital build its Spaceport.
            if let Some(destination) = v
                .legal_trade_destinations(unit)
                .into_iter()
                .filter(|&id| v.own_city(id).is_some())
                .max_by_key(|&id| {
                    v.trade_offer(origin, id, &[]).map(|offer| {
                        let y = offer.dispatched;
                        (y.production, y.food)
                    })
                })
            {
                return Some(Command::Unit(UnitOrder::EstablishTradeRoute {
                    trader: unit,
                    destination,
                }));
            }
        }
        if rome && r.unit(u.kind).class == c6_rules::UnitClass::Ranged {
            if let Some(promotion) = v.iter_legal_promotions(unit).next() {
                return Some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion }));
            }
            if u.kind == i.slinger && v.can_upgrade_unit(unit) {
                return Some(Command::Unit(UnitOrder::UpgradeUnit { unit }));
            }
            if let Some(t) = v.iter_legal_attacks(unit).min_by_key(|t| t.target_hp) {
                return Some(Command::Combat(c6_sim::CombatOrder::Attack {
                    attacker: unit,
                    mode: t.mode,
                    plot: t.target_plot,
                }));
            }
        }
        if u.kind == i.warrior && rome {
            // Defend the first expansion corridor. New recruits can start
            // stacked on the capital and cannot automate until they separate.
            if let Some(promotion) = v.iter_legal_promotions(unit).next() {
                return Some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion }));
            }
            if v.is_overstacked(unit)
                && let Some(to) = v
                    .iter_legal_step_moves(unit)
                    .min_by_key(|&p| v.distance(p, PlotId::new(16 * 44 + 33)))
            {
                return Some(Command::Movement(MovementOrder::MoveUnit { unit, to }));
            }
            if u.escort.is_some() {
                continue;
            }
            if let Some((charge, _)) = v.owned_units().find(|(id, settler)| {
                settler.kind == i.settler && settler.plot == u.plot && v.can_escort(unit, *id)
            }) {
                return Some(Command::Movement(MovementOrder::Escort {
                    guard: unit,
                    charge,
                }));
            }
            // Send the opening Warrior north toward Mohenjo-Daro before exploring.
            if v.owned_units().next().is_some_and(|(id, _)| id == unit)
                && !v.is_discovered(PlotId::new(516))
            {
                let destination = PlotId::new(560);
                if v.can_queue_move_to(unit, destination) {
                    return Some(Command::Movement(MovementOrder::MoveTo {
                        unit,
                        destination,
                    }));
                }
            }

            if let Some(t) = v.iter_legal_attacks(unit).find(|t| {
                t.forecast.attacker_damage < i32::from(u.hp)
                    && t.forecast.defender_damage >= i32::from(t.target_hp)
            }) {
                return Some(Command::Combat(c6_sim::CombatOrder::Attack {
                    attacker: unit,
                    mode: t.mode,
                    plot: t.target_plot,
                }));
            }
            if v.owned_units().next().is_some_and(|(id, _)| id == unit)
                && u.standing_order == c6_state::StandingOrder::None
            {
                let cmd = Command::Movement(MovementOrder::AutomateExplore { unit });
                if valid(&cmd) {
                    return Some(cmd);
                }
            }
        }
        if let Some(person) = v.great_person_identity(unit) {
            use c6_rules::great_people::{actions::Site, individuals};
            if v.can_activate_great_person(unit) {
                return Some(Command::Unit(UnitOrder::ActivateGreatPerson { unit }));
            }
            if let Some(action) = individuals()
                .find(|(id, _)| *id == person)
                .unwrap()
                .1
                .action()
            {
                let role = match action.site {
                    Site::District(d) => d,
                    Site::SpaceProject => c6_rules::DistrictRole::Spaceport,
                    Site::Near(kind) => {
                        use c6_rules::great_people::actions::Surrounding;
                        let mut q = v.spatial_queries();
                        let destination = q
                            .reach(unit, 2)
                            .iter()
                            .filter(|step| step.can_stop && step.plot != u.plot)
                            .filter_map(|step| {
                                let count = v
                                    .neighbors(step.plot)
                                    .into_iter()
                                    .filter(|&p| {
                                        !p.is_none()
                                            && v.remembered_plot(p).is_some_and(|tile| match kind {
                                                Surrounding::Mountain => {
                                                    tile.terrain == c6_rules::Terrain::Mountain
                                                }
                                                Surrounding::Rainforest => {
                                                    tile.feature == c6_rules::Feature::Rainforest
                                                }
                                                Surrounding::NaturalWonder => {
                                                    v.natural_wonder(p).is_some()
                                                }
                                            })
                                    })
                                    .count();
                                (count > 0).then_some((count, step.plot))
                            })
                            .max_by_key(|&(n, _)| n);
                        if let Some((_, destination)) = destination {
                            return Some(Command::Movement(MovementOrder::MoveTo {
                                unit,
                                destination,
                            }));
                        }
                        continue;
                    }
                    _ => continue,
                };
                if let Some(destination) = v
                    .owned_cities()
                    .flat_map(|(_, c)| &c.districts)
                    .filter_map(|&id| sim.state().districts().get(id))
                    .filter(|d| r.district(d.kind).role == role)
                    .map(|d| d.plot)
                    .find(|&q| v.can_queue_move_to(unit, q))
                {
                    return Some(Command::Movement(MovementOrder::MoveTo {
                        unit,
                        destination,
                    }));
                }
            }
        }
        if u.kind == i.settler {
            if v.can_found_city(unit) {
                return Some(Command::Unit(UnitOrder::FoundCity {
                    settler: unit,
                    name: String::new(),
                }));
            }
            for (x, y) in SITES {
                let destination = PlotId::new(y * 44 + x);
                if v.owned_cities()
                    .all(|(_, c)| v.distance(c.plot, destination) >= 4)
                    && v.can_queue_move_to(unit, destination)
                {
                    return Some(Command::Movement(MovementOrder::MoveTo {
                        unit,
                        destination,
                    }));
                }
            }
        }
        if u.kind == i.builder {
            if let Some(destination) = launch_site {
                if v.can_contribute_project_production(unit) {
                    return Some(Command::Unit(UnitOrder::ProjectProduction { unit }));
                }
                if v.can_queue_move_to(unit, destination) {
                    return Some(Command::Movement(MovementOrder::MoveTo {
                        unit,
                        destination,
                    }));
                }
                continue;
            }
            if sim.state().board().improvement(u.plot).is_none()
                && let Some(improvement) = v.legal_improvements(unit).first().copied()
            {
                return Some(Command::Unit(UnitOrder::ImproveTile {
                    builder: unit,
                    improvement,
                }));
            }
            let mut plots: Vec<_> = v
                .owned_cities()
                .flat_map(|(id, _)| v.worker_plots(id))
                .filter(|&q| {
                    v.distance(u.plot, q) < 6
                        && sim.state().board().improvement(q).is_none()
                        && !v.worker_improvements_at(q).is_empty()
                })
                .collect();
            plots.sort_by_key(|&q| {
                (
                    sim.state().board().resource(q).is_none(),
                    v.distance(u.plot, q),
                )
            });
            if let Some(destination) = plots.into_iter().find(|&q| v.can_queue_move_to(unit, q)) {
                return Some(Command::Movement(MovementOrder::MoveTo {
                    unit,
                    destination,
                }));
            }
        }
    }
    None
}

fn science(v: &PlayerView) -> Option<Command> {
    use ProgressionOrder::ChooseTech;
    let p = v.player();
    let r = v.rules();
    let keys = [
        "pottery",
        "writing",
        "mining",
        "animal_husbandry",
        "archery",
        "irrigation",
        "masonry",
        "wheel",
        "currency",
        "horseback_riding",
        "apprenticeship",
        "mathematics",
        "education",
        "industrialization",
        "chemistry",
        "rocketry",
        "satellites",
        "nanotechnology",
        "smart_materials",
        "offworld_mission",
        "robotics",
        "nuclear_fusion",
    ];

    for key in keys {
        let Some(goal) = r.techs.iter().find(|d| d.key == key && !p.has_tech(d.kind)) else {
            continue;
        };
        let needed = path(goal.kind.index(), |n| {
            v.technology_node(r.techs[n].kind)
                .map_or(c6_core::BitMask128::EMPTY, |node| node.prereqs)
        });
        if let Some(tech) = v
            .iter_available_techs()
            .find(|k| needed.contains(k.index()))
        {
            return Some(Command::Progression(ChooseTech { tech }));
        }
    }
    // Reveal Future nodes before spending science on unrelated military branches.
    let tech = v.iter_available_techs().max_by_key(|&k| r.tech(k).era)?;
    Some(Command::Progression(ChooseTech { tech }))
}

fn culture(v: &PlayerView) -> Option<Command> {
    use ProgressionOrder::ChooseCivic;
    let p = v.player();
    let r = v.rules();

    for key in [
        "early_empire",
        "political_philosophy",
        "feudalism",
        "exploration",
        "class_struggle",
        "globalization",
    ] {
        let Some(goal) = r
            .civics
            .iter()
            .find(|d| d.key == key && !p.has_civic(d.kind))
        else {
            continue;
        };
        let needed = path(goal.kind.index(), |n| r.civics[n].prereqs);
        if let Some(civic) = v
            .iter_available_civics()
            .find(|k| needed.contains(k.index()))
        {
            return Some(Command::Progression(ChooseCivic { civic }));
        }
    }
    None
}

// Follow revealed prerequisites only. Future nodes remain hidden until unlocked.
fn path(goal: usize, prereqs: impl Fn(usize) -> c6_core::BitMask128) -> c6_core::BitMask128 {
    let mut needed = c6_core::BitMask128::EMPTY;
    needed.insert(goal);
    loop {
        let before = needed;
        for n in before.iter_ones() {
            needed.0 |= prereqs(n).0
        }
        if before == needed {
            return needed;
        }
    }
}

// Base Projects + XP2 ProjectPrereqs, Technologies and TechnologyRandomCosts.
// The two Future unlocks draw their parents at match creation.
#[test]
fn stock_space_race_links_and_future_unlocks() {
    let (r, i) = c6_rules::stock_rules();
    let port = r.district(i.spaceport);
    assert_eq!(
        (port.prereq_tech, port.cost, port.hills),
        (Some(i.rocketry), 1800, Some(false))
    );
    let sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let v = PlayerView::from_simulator(&sim, ROME).unwrap();
    for (stage, kind, parent, unlock, cost) in [
        (0, i.earth_satellite, None, "rocketry", 900),
        (
            1,
            i.moon_landing,
            Some(i.earth_satellite),
            "satellites",
            1500,
        ),
        (
            2,
            i.mars_colony,
            Some(i.moon_landing),
            "nanotechnology",
            1800,
        ),
        (3, i.exoplanet, Some(i.mars_colony), "smart_materials", 2100),
        (
            4,
            i.lagrange_laser,
            Some(i.exoplanet),
            "offworld_mission",
            600,
        ),
        (
            4,
            i.terrestrial_laser,
            Some(i.exoplanet),
            "offworld_mission",
            600,
        ),
    ] {
        let p = r.project(kind);
        assert_eq!(
            (p.district, p.cost, p.prerequisite),
            (i.spaceport, cost, parent)
        );
        assert_eq!(p.space.unwrap().required_stage(), stage);
        assert_eq!(p.once_per_player, stage < 4);
        let tech = r.tech(p.prereq_tech.unwrap());
        assert_eq!(tech.key, unlock);
        let node = sim.state().technology_node(tech);
        let fixed: &[&str] = match stage {
            0 => &["radio", "chemistry"],
            1 => &["advanced_flight", "rocketry"],
            2 => &["composites"],
            _ => {
                assert!(v.technology_node(tech.kind).is_none());
                assert!(!node.prereqs.is_empty());
                if stage == 3 {
                    assert!(matches!(node.cost, 2200 | 2300));
                } else {
                    assert_eq!(node.cost, 2500);
                }
                let previous = r
                    .techs
                    .iter()
                    .map(|d| sim.state().technology_node(d).cost)
                    .filter(|&x| x < node.cost)
                    .max()
                    .unwrap();
                assert!(
                    node.prereqs
                        .iter_ones()
                        .all(|n| sim.state().technology_node(&r.techs[n]).cost == previous)
                );
                continue;
            }
        };
        assert_eq!(node.cost, [1480, 1850, 2155][stage as usize]);
        assert_eq!(node.prereqs.count() as usize, fixed.len());
        assert!(
            node.prereqs
                .iter_ones()
                .all(|n| fixed.contains(&r.techs[n].key.as_str()))
        );
    }
}
