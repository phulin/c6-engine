//! A scripted Science campaign on the README Duel with live production,
//! unit orders and randomized Future tech prerequisites.
use c6_ai::{HeuristicPolicy, MatchSnapshot, NpcDriver, Policy};
use c6_core::{BuildingKind, DistrictKind, GovernmentKind, ProjectKind, TechKind, UnitKind};
use c6_core::{PlayerId, PlotId};
use c6_rules::{CityState, Leader};
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::state::ProductionItem::*;
use c6_sim::state::{Phase, VictoryKind};
use c6_sim::{
    CityOrder, Command, MovementOrder, Obligation, ProgressionOrder, Simulator, UnitOrder,
};
use c6_view::PlayerView;

#[path = "campaign/finish.rs"]
mod finish;

const ROME: PlayerId = PlayerId::new(0);
const QIN: PlayerId = PlayerId::new(1);
#[test]
fn trajan_reaches_another_star_from_the_ancient_start() {
    let mut sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let mut rng = sim.state().rng().policy;
    let mut npc = NpcDriver::new();
    let mut policy = [HeuristicPolicy::new(), HeuristicPolicy::new()];
    let mut acted = vec![];
    let missions = [
        ProjectKind::EarthSatellite,
        ProjectKind::MoonLanding,
        ProjectKind::MarsColony,
        ProjectKind::Exoplanet,
    ];
    let mut launches = vec![];
    let mut port = None;
    let mut distance = 0u16;
    let mut accelerated = false;
    let mut zanzibar_imports = false;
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
        let decision = if a != ROME && a != QIN {
            npc.decide(&sim)
        } else {
            npc.observe_major(&v);
            let cmd = orders(&sim, &v, &mut acted).unwrap_or_else(|| {
                if v.iter_obligations().next().is_some() {
                    policy[a.index()].choose_command(&v, &mut rng)
                } else {
                    Command::EndTurn
                }
            });
            if cmd == Command::EndTurn {
                npc.finish_major(&v);
                acted.clear()
            }
            cmd.into()
        };
        let cmd = decision.command().clone();
        let before = s.players().get(ROME).unwrap().space;
        let turn = s.turn();
        if let Command::City(CityOrder::Produce {
            append: false,
            city,
            item,
        }) = cmd
        {
            let cost = match item {
                District { kind, .. } if kind == DistrictKind::Spaceport => {
                    assert!(v.player().has_tech(TechKind::Rocketry));
                    Some(1800)
                }
                Project(k) if v.rules().project(k).space.is_some() => {
                    let project = v.rules().project(k);
                    assert_eq!(port, Some(city));
                    assert_eq!(project.district, DistrictKind::Spaceport);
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
        let voting = !s.congress().agenda.is_empty();
        let result = if before.space_stage == 4
            && matches!(cmd, Command::EndTurn | Command::Vote(_))
            && distance + c6_sim::progression::space::speed(sim.rules(), s, ROME) >= 50
        {
            finish::replay(&mut sim, decision)
        } else {
            sim.trace_decision(a, decision)
                .unwrap_or_else(|e| panic!("{turn} {a:?} {cmd:?} {e:?}"))
        };
        let state = sim.state();
        let rome = state.players().get(ROME).unwrap();
        if a == ROME
            && matches!(
                cmd,
                Command::Diplomacy(c6_sim::DiplomacyOrder::SendEnvoy { .. })
            )
        {
            zanzibar_imports |= state.has_city_state_bonus(ROME, CityState::Zanzibar);
        }
        for event in result.iter().cloned() {
            match event {
                c6_sim::Observation::ProductionCompleted {
                    city,
                    item: District { kind, .. },
                } if kind == DistrictKind::Spaceport => {
                    assert_eq!(city, rome.capital);
                    assert!(port.replace(city).is_none());
                    println!("Spaceport on turn {}", state.turn());
                }
                c6_sim::Observation::ProductionCompleted {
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
                        if k == ProjectKind::EarthSatellite {
                            assert_eq!(
                                rome.discovered.count_ones() as usize,
                                state.board().plot_count()
                            )
                        }
                    } else {
                        assert!(
                            k == ProjectKind::TerrestrialLaser || k == ProjectKind::LagrangeLaser
                        )
                    }
                }
                _ => {}
            }
        }
        if rome.space.expedition_distance > distance {
            let now = rome.space.expedition_distance;
            let speed = now - distance;
            assert_eq!(before.space_stage, 4);
            assert_eq!(distance, before.expedition_distance);
            distance += speed;
            assert_eq!(distance, now);
            accelerated |= speed > 1;
            if distance >= 50 {
                finish::check(
                    &sim,
                    &result,
                    ROME,
                    VictoryKind::Science,
                    turn + u32::from(!voting),
                    Some(ROME),
                );
            }
            assert_eq!(
                state.victory().is_some(),
                distance >= 50,
                "turn {}: {:?} after {distance} light-years",
                state.turn(),
                state.victory()
            );
        }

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
    assert!(zanzibar_imports);
}

// Waypoints radiate west and north from the Roman start on this 44-wide map.
const SITES: [(u32, u32); 10] = [
    (37, 12),
    (33, 16),
    (29, 12),
    (29, 16),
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
                .find(|d| d.kind == DistrictKind::Spaceport && d.completed)
        })
        .map(|d| d.plot);
    if let Some(ob) = v.iter_obligations().next() {
        return match ob {
            Obligation::ChooseTech => science(v),
            Obligation::ChooseCivic => culture(v),
            Obligation::ChooseProduction(city) => {
                production(v, city, society && launch_site.is_some())
            }
            Obligation::ConsiderGovernment => [
                GovernmentKind::Communism,
                GovernmentKind::MerchantRepublic,
                GovernmentKind::ClassicalRepublic,
            ]
            .into_iter()
            .take_while(|&g| g != p.government)
            .map(|government| Command::Progression(SetGovernment { government }))
            .find(valid),
            Obligation::Vote(issue) => {
                use c6_sim::state::congress::*;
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
        // Start a newly unlocked launch even if Rome is training a trader
        // or building campus infrastructure. Keep an active launch intact.
        let home = v.own_city(capital)?;
        // Keep Logistics and its district construction or repair running
        // while the existing stations need power.
        if !(home.terrestrial_lasers > 0
            && (home.powered_by_project(r)
                || (!home.powered_by_project(r)
                    && home
                        .required_power(r)
                        .saturating_sub(home.temporary_power())
                        > v.free_city_power(capital).unwrap_or(0).max(0) as u16)))
            && home
                .queue
                .first()
                .is_some_and(|o| !matches!(o.item, Project(k) if r.project(k).space.is_some()))
            && let Some(item) = v
                .iter_producible_items(capital)
                .collect::<Vec<_>>()
                .into_iter()
                .find(|item| matches!(item, Project(k) if r.project(*k).space.is_some()))
        {
            return Some(Command::City(CityOrder::Produce {
                append: false,
                city: capital,
                item,
            }));
        }
    }
    // Let new cities grow before switching their farms to specialist jobs.
    if rome {
        for (city, c) in v.owned_cities() {
            let focus = c6_sim::state::CitizenFocus::Science;
            if city != capital
                && (c.population >= 7
                    || c.has_building(BuildingKind::University) && c.population >= 4)
                && c.citizen_focus != focus
                && c.has_building(BuildingKind::Library)
            {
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
        // Rome wants luxuries for its expansion cities. Qin earns culture from buildings.
        let patron = if rome {
            CityState::Zanzibar
        } else {
            CityState::Ayutthaya
        };
        for (city_state, _, _) in v.iter_known_players() {
            if sim
                .state()
                .players()
                .get(city_state)
                .filter(|_| city_state == v.actor() || v.has_met(city_state))
                .and_then(|p| p.city_state)
                == Some(patron)
                && v.can_send_envoy(city_state)
            {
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
        if let Some(target) = v.iter_site_strikes(StrikeSite::City(city)).next() {
            return Some(Command::Combat(c6_sim::CombatOrder::Strike(
                StrikeSite::City(city),
                target,
            )));
        }
    }
    if let Some(cmd) = units(sim, v, acted, launch_site.filter(|_| society)) {
        return Some(cmd);
    }
    if rome && p.gold > 10000 {
        for (city, c) in v.owned_cities() {
            for item in [
                Unit(UnitKind::Trader),
                Building(BuildingKind::Library),
                Building(BuildingKind::University),
                Building(BuildingKind::ResearchLab),
                Unit(UnitKind::Builder),
            ] {
                if item == Unit(UnitKind::Trader) && (city != capital || p.cities.len() < 2) {
                    continue;
                }
                if item == Unit(UnitKind::Builder) {
                    // Stockpile a Royal Society crew at Rome, even after
                    // all workable plots have improvements.
                    let space_crew = city == capital && society && launch_site.is_some();
                    if v.owned_units()
                        .any(|(_, u)| u.kind == UnitKind::Builder && v.distance(u.plot, c.plot) < 4)
                        || !space_crew
                            && !v.worker_plots(city).into_iter().any(|q| {
                                sim.state().board().improvement(q).is_none()
                                    && !v.worker_improvements_at(q).is_empty()
                            })
                    {
                        continue;
                    }
                }
                let cmd = Command::City(CityOrder::Purchase {
                    currency: c6_sim::economy::Currency::Gold,
                    city,
                    item,
                });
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
        "five_year_plan",
        "natural_philosophy",
        "rationalism",
        "triangular_trade",
        "ecommerce",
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
// Royal Society builders while archers defend the settlements.
fn production(v: &PlayerView, city: c6_core::CityId, builders: bool) -> Option<Command> {
    let p = v.player();
    let r = v.rules();
    let rome = v.actor() == ROME;
    let capital = p.capital;
    let opts = v.iter_producible_items(city).collect::<Vec<_>>();
    let town = v.own_city(city)?;
    let fund_research = rome && city != capital && town.has_building(BuildingKind::Market);
    // Once labs are unlocked, keep satellite campuses funding the
    // remaining technologies throughout spaceport construction.
    let launch_research = fund_research && p.has_tech(TechKind::Chemistry);
    let count = p.cities.len()
        + v.owned_units()
            .filter(|(_, u)| u.kind == UnitKind::Settler)
            .count()
        + v.owned_cities()
            .filter(|(_, c)| {
                c.queue
                    .first()
                    .is_some_and(|x| x.item == Unit(UnitKind::Settler))
            })
            .count();
    // Hold the settlement corridor even after the original escorts fall.
    let needs_guard = rome
        && !p.has_tech(r.building(BuildingKind::Factory).prereq_tech.unwrap())
        && !v.owned_units().any(|(_, u)| {
            r.unit(u.kind).class == c6_rules::UnitClass::Ranged
                && v.distance(u.plot, town.plot) <= 1
        });
    // Run Industrial Zone Logistics to power a terrestrial laser before
    // building another station that would add to the shortfall.
    let needs_power = rome
        && town.terrestrial_lasers > 0
        && (!town.powered_by_project(r)
            && town
                .required_power(r)
                .saturating_sub(town.temporary_power())
                > v.free_city_power(city).unwrap_or(0).max(0) as u16);
    let score = |&item: &c6_sim::state::ProductionItem| match item {
        Project(k)
            if needs_power
                && r.project(k)
                    .activity
                    .as_ref()
                    .is_some_and(|a| a.fully_powered) =>
        {
            1010
        }
        RepairDistrict(id)
            if needs_power
                && v.own_district(id)
                    .is_some_and(|d| d.kind == DistrictKind::IndustrialZone) =>
        {
            1005
        }
        District { kind, .. } if needs_power && kind == DistrictKind::IndustrialZone => 1005,
        Project(k) if r.project(k).space.is_some() && rome => 1000,
        District { kind, .. } if kind == DistrictKind::Spaceport && rome && city == capital => 990,
        // Use Oxford's two free advances before committing to the space race.
        Wonder { kind, .. } if rome && r.wonder(kind).key == "oxford_university" => 870,
        RepairDistrict(_) | RepairBuilding(_) => 950,
        Unit(k) if k == UnitKind::Warrior && rome && p.unit_built_count(k) < 3 => 925,
        Unit(k) if needs_guard && k == UnitKind::Archer => 910,
        Unit(k) if needs_guard && k == UnitKind::Slinger => 900,
        // Protect the capital's Campus while the other cities expand.
        Building(k) if rome && k == BuildingKind::AncientWalls => 805,
        Unit(k)
            if k == UnitKind::Settler
                && rome
                && count < SITES.len()
                && (count < 3 || town.population >= 4 || p.cities.get(1) == Some(&city))
                && !p.has_tech(r.building(BuildingKind::Factory).prereq_tech.unwrap())
                && (city == capital) == (count < 3) =>
        {
            if count < 3 {
                940
            } else if count < 7 {
                // Expand before universities and markets while the
                // settlement corridor is still defended.
                860
            } else {
                770
            }
        }
        District { kind, .. }
            if kind == DistrictKind::Government && rome && p.cities.get(1) == Some(&city) =>
        {
            // Build the Ancestral Hall early enough to supply expansion
            // cities with a builder on founding.
            865
        }
        Building(k)
            if matches!(
                r.building(k).key.as_str(),
                "gov_wide" | "gov_citystates" | "gov_science"
            ) =>
        {
            865
        }
        Unit(k) if k == UnitKind::Trader && city == capital && p.cities.len() >= 2 => 855,
        Building(k) if k == BuildingKind::Monument => 920,
        Building(k)
            if rome && k == BuildingKind::Granary && city != capital && town.population < 4 =>
        {
            825
        }
        District { kind, plot } if kind == DistrictKind::Campus => {
            850 + v.district_site_yields(kind, plot).unwrap().science / 100
        }
        Building(k)
            if [
                BuildingKind::Library,
                BuildingKind::University,
                BuildingKind::ResearchLab,
            ]
            .contains(&k) =>
        {
            840
        }
        Building(k)
            if [
                BuildingKind::Granary,
                BuildingKind::WaterMill,
                BuildingKind::AncientWalls,
            ]
            .contains(&k) =>
        {
            760
        }
        District { kind, plot } if kind == DistrictKind::IndustrialZone => {
            700 + v.district_site_yields(kind, plot).unwrap().production / 100
        }
        Building(k)
            if [
                BuildingKind::Workshop,
                BuildingKind::Factory,
                BuildingKind::CoalPowerPlant,
            ]
            .contains(&k)
                && (city == capital || k == BuildingKind::Workshop) =>
        {
            690
        }
        // Every new lab needs upkeep. Secure a trade slot and domestic
        // production for Rome before starting expensive lab construction.
        District { kind, .. }
            if kind == DistrictKind::CommercialHub
                && city != capital
                && rome
                && town.has_building(BuildingKind::Library) =>
        {
            841
        }
        Building(k) if k == BuildingKind::Market && rome => 842,
        District { kind, .. } if kind == DistrictKind::CommercialHub && city != capital => 775,
        Unit(k)
            if k == UnitKind::Builder
                && city != capital
                && builders
                && v.owned_units().filter(|(_, u)| u.kind == k).count() < 7 =>
        {
            835
        }
        Building(k) if r.building(k).key == "stock_exchange" => 739,
        Building(k) if [BuildingKind::Market, BuildingKind::Bank].contains(&k) => 810,
        // Put the satellite cities on research after they have a Market.
        // Reserve the capital for the industrial buildings and space missions.
        Project(k) if r.project(k).key == "campus_research_grants" => {
            if launch_research {
                // Fund Future technologies while the capital builds its
                // missions, retaining a small crew for the Royal Society.
                if v.owned_units()
                    .filter(|(_, u)| u.kind == UnitKind::Builder)
                    .count()
                    >= 2
                {
                    837
                } else {
                    830
                }
            } else if fund_research {
                745
            } else {
                500
            }
        }
        Unit(k) if k == UnitKind::Builder && city != capital => 100,
        _ => 0,
    };
    let item = opts.into_iter().max_by_key(score)?;
    Some(Command::City(CityOrder::Produce {
        append: false,
        city,
        item,
    }))
}

fn units(
    sim: &Simulator,
    v: &PlayerView,
    acted: &mut Vec<c6_core::UnitId>,
    launch_site: Option<PlotId>,
) -> Option<Command> {
    let r = v.rules();
    let rome = v.actor() == ROME;
    let valid = |c: &Command| sim.validate(v.actor(), c).is_ok();
    for (unit, u) in v.owned_units() {
        if u.movement.is_zero() || acted.contains(&unit) {
            continue;
        }
        acted.push(unit);
        if u.kind == UnitKind::Trader
            && let Some(origin) = v.idle_trader_origin(unit)
        {
            // Prefer domestic routes that help the capital build its Spaceport.
            if let Some(destination) = v
                .legal_trade_destinations(unit)
                .into_iter()
                .filter(|&id| v.own_city(id).is_some())
                .max_by_key(|&id| {
                    v.trade_search().bid(origin, id, None).map(|offer| {
                        let y = offer.dispatched_q8.hundredths();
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
            if u.kind == UnitKind::Slinger && v.upgrade_quote(unit).is_some() {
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
        if u.kind == UnitKind::Warrior && rome {
            // Defend the first expansion corridor. New recruits can start
            // stacked on the capital and cannot automate until they separate.
            if let Some(promotion) = v.iter_legal_promotions(unit).next() {
                return Some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion }));
            }
            if v.own_unit(unit)
                .is_some_and(|u| c6_sim::movement::orders::observed_crowded(sim.world(), u))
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
                settler.kind == UnitKind::Settler
                    && settler.plot == u.plot
                    && v.can_escort(unit, *id)
            }) {
                return Some(Command::Movement(MovementOrder::Escort {
                    guard: unit,
                    charge,
                }));
            }
            // Send the opening Warrior toward Ayutthaya before exploring.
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
                && u.standing_order == c6_sim::state::StandingOrder::None
            {
                let cmd = Command::Movement(MovementOrder::AutomateExplore { unit });
                if valid(&cmd) {
                    return Some(cmd);
                }
            }
        }
        if let Some(person) = v
            .own_unit(unit)
            .and_then(|_| sim.state().great_people().individual(unit))
        {
            use c6_rules::great_people::{actions::Site, individuals};
            if c6_sim::progression::great_people::actions::prepare(sim.world(), v.actor(), unit)
                .is_some()
            {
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
                        let mut q = v.spatial_queries(Default::default());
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
        if u.kind == UnitKind::Settler {
            if v.can_found_city(unit) {
                return Some(Command::Unit(UnitOrder::FoundCity {
                    settler: unit,
                    name: String::new(),
                }));
            }
            // Skip threatened or invalid destinations so a blocked approach
            // cannot strand successive settlers at the same waypoint.
            let raiders: Vec<_> = v
                .iter_visible_foreign_units()
                .filter(|e| v.is_at_war(e.owner) && r.unit(e.kind).is_combat())
                .map(|e| e.plot)
                .collect();
            for (x, y) in SITES {
                let destination = PlotId::new(y * 44 + x);
                if raiders.iter().all(|&e| v.distance(e, destination) > 2)
                    && (!v.is_discovered(destination) || v.observed_found_site(destination))
                    && v.owned_cities()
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
        if u.kind == UnitKind::Builder {
            if let Some(destination) = launch_site {
                if c6_sim::economy::district_charge::prepare_project(
                    sim.rules(),
                    sim.state(),
                    v.actor(),
                    unit,
                )
                .is_some()
                {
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

#[path = "duel_science/stock.rs"]
mod stock;
