use super::*;
use c6_core::{CivicKind, DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_core::{Direction, RouteTier, Yields};
use c6_rules::{Era, Leader};
use c6_sim::state::{ProductionItem, diplomacy::WarCause};
use c6_sim::{DiplomacyOrder, movement::max_movement};

fn persia(w: &mut WorldMut<'_>, owner: PlayerId) {
    let p = w.player_facts_mut(owner).unwrap();
    p.leader = Some(Leader::Cyrus);
    let p = w.player_mut(owner).unwrap();
    p.unique_units.insert(immortal().index());
}
fn immortal() -> UnitKind {
    let r = stock_rules();
    r.leader(Some(Leader::Cyrus))
        .unwrap()
        .unit(UnitKind::Swordsman)
}
fn complete(w: &mut WorldMut<'_>, city: CityId, kind: c6_core::DistrictKind, p: PlotId) {
    economy::complete_item(w, city, ProductionItem::District { kind, plot: p });
}

#[test]
fn surprise_declaration_caps_grievances_and_combat_weariness_without_refreshing_current_moves() {
    let r = stock_rules();
    let (mut sim, (guard, worker)) = scenario(&[PlayerKind::Major; 2], |w| {
        persia(w, A);
        found(w, A, 2);
        found(w, B, 17);
        w.set_met(A, B);
        w.set_turn(4);
        w.set_world_era(Era::Classical);
        spawn(w, B, UnitKind::Warrior, 8);
        (
            spawn(w, A, UnitKind::Warrior, 7),
            spawn(w, A, UnitKind::Builder, 5),
        )
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    let s = sim.state();
    assert_eq!(s.diplomacy().war_cause(A, B), Some(WarCause::Surprise));
    assert_eq!(s.diplomacy().get(A, B).grievances, 100);
    assert_eq!(s.players().get(A).unwrap().surprise_war_turn, Some(4));
    assert_eq!(
        s.units().get(guard).unwrap().movement,
        MovementPoints::from_whole(2)
    );
    assert_eq!(max_movement(r, s, guard), MovementPoints::from_whole(4));
    attack(&mut sim, guard, 8);
    assert_eq!(sim.state().diplomacy().get(A, B).weariness, 2 * (16 + 6));
    for (turn, moves) in [(14, 4), (15, 2)] {
        let reloaded = super::pacts::reload(&sim, A, turn);
        let mut state = reloaded.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .end_war(A, B, false);
        assert_eq!(
            max_movement(r, &state, worker),
            MovementPoints::from_whole(moves)
        );
    }
}
#[test]
fn movement_is_reserved_for_major_surprise_wars() {
    for (receiver, cause, turn) in [
        (PlayerKind::Major, WarCause::Formal, 4),
        (PlayerKind::CityState, WarCause::Surprise, 4),
        (PlayerKind::Major, WarCause::Surprise, 0),
    ] {
        let (sim, u) = scenario(&[PlayerKind::Major, receiver], |w| {
            persia(w, A);
            found(w, A, 2);
            found(w, B, 17);
            w.set_met(A, B);
            w.set_turn(turn);
            w.begin_war(A, B, cause);
            spawn(w, A, UnitKind::Warrior, 7)
        });
        assert_eq!(
            max_movement(sim.rules(), sim.state(), u),
            MovementPoints::from_whole(2)
        );
    }
}

#[test]
fn martial_law_needs_both_garrison_and_occupation() {
    let r = stock_rules();
    for (occupied, garrison) in [(true, true), (false, true), (true, false)] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            persia(w, A);
            let home = found(w, A, 2);
            found(w, B, 17);
            w.edit_city(home, |c| c.occupied = occupied);
            if garrison {
                spawn(w, A, UnitKind::Warrior, 2);
            }
            home
        });
        let mut baseline = sim.snapshot();
        baseline
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .player_facts_mut(A)
            .unwrap()
            .leader = None;
        let loyalty = |s: &GameState| {
            c6_sim::diplomacy::loyalty::loyalty_per_turn_q8(
                c6_sim::World::from_parts(r, s, sim.runtime()),
                city,
            )
        };
        assert_eq!(
            loyalty(sim.state()) - loyalty(&baseline),
            if occupied && garrison { 5 * 256 } else { 0 }
        );
    }
}
#[test]
fn satrapies_grants_capacity_only_with_political_philosophy_and_pays_only_domestic_routes() {
    let r = stock_rules();
    let (sim, (home, other, foreign)) = scenario(&[PlayerKind::Major; 2], |w| {
        persia(w, A);
        (found(w, A, 2), found(w, A, 9), found(w, B, 17))
    });
    let mut baseline = sim.snapshot();
    baseline
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_facts_mut(A)
        .unwrap()
        .leader = None;
    let route = |to| {
        economy::trade::route_yields(r, sim.state(), home, to)
            - economy::trade::route_yields(r, &baseline, home, to)
    };
    assert_eq!(route(other), Yields::whole(0, 0, 2, 0, 1, 0));
    assert_eq!(route(foreign), Yields::ZERO);
    let mut state = sim.snapshot();
    let capacity = |s: &GameState| economy::trade::trade_capacity(r, s, A);
    assert_eq!(capacity(&state), capacity(&baseline));
    for s in [&mut baseline, &mut state] {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .player_facts_mut(A)
            .unwrap()
            .civics
            .insert(CivicKind::PoliticalPhilosophy.index());
    }
    assert_eq!(capacity(&state), capacity(&baseline) + 1);
}

#[test]
fn road_tier_follows_plot_owner_including_foreign_engineers() {
    let (mut sim, engineers) = scenario(&[PlayerKind::Major; 2], |w| {
        persia(w, B);
        found(w, A, 2);
        found(w, B, 17);
        [3, 9, 16].map(|x| spawn(w, A, UnitKind::MilitaryEngineer, x))
    });
    for (engineer, tier) in
        engineers
            .into_iter()
            .zip([RouteTier::Ancient, RouteTier::Ancient, RouteTier::Classical])
    {
        assert_eq!(
            c6_sim::economy::routes::prepare(sim.rules(), sim.state(), A, engineer)
                .map(|plan| plan.tier),
            Some(tier)
        );
        let plot = sim.state().units().get(engineer).unwrap().plot;
        sim.execute(A, Command::Unit(UnitOrder::BuildRoute { engineer }))
            .unwrap();
        assert_eq!(sim.state().board().route(plot), tier);
    }
}

#[test]
fn immortal_replaces_swordsman_and_can_use_both_attack_modes() {
    let r = stock_rules();
    let (sim, (city, warrior, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
        persia(w, A);
        let home = found(w, A, 2);
        found(w, B, 17);
        let p = w.player_facts_mut(A).unwrap();
        p.techs.insert(TechKind::IronWorking.index());
        let p = w.player_mut(A).unwrap();
        p.set_gold(100000);
        p.strategic_stock[ResourceKind::Iron.index()] = 10;
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Warrior, 8);
        spawn(w, B, UnitKind::Warrior, 9);
        (
            home,
            spawn(w, A, UnitKind::Warrior, 2),
            spawn(w, A, immortal(), 7),
        )
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let items = view.iter_producible_items(city).collect::<Vec<_>>();
    assert!(
        items.contains(&ProductionItem::Unit(immortal()))
            && !items.contains(&ProductionItem::Unit(UnitKind::Swordsman))
    );
    assert_eq!(
        economy::actions::prepare_upgrade(r, sim.state(), A, warrior)
            .unwrap()
            .next_kind,
        immortal()
    );
    for (mode, x) in [(AttackMode::Melee, 8), (AttackMode::Ranged, 9)] {
        assert!(view.can_attack(attacker, mode, plot(x)));
        let mut sim = Simulator::from_snapshot(sim.snapshot());
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode,
                plot: plot(x),
            }),
        )
        .unwrap();
        assert_eq!(
            sim.state().units().get(attacker).unwrap().hp == 100,
            mode == AttackMode::Ranged
        );
    }
}

#[test]
fn pairidaeza_uses_named_operating_districts_across_borders_and_flight_counts_only_its_culture() {
    let r = stock_rules();
    let (mut sim, (builder, holy, adjacent)) = scenario(&[PlayerKind::Major; 2], |w| {
        persia(w, A);
        let home = found(w, A, 3);
        let abroad = found(w, B, 10);
        let [holy, commercial, theater, adjacent] = [
            Direction::East,
            Direction::SouthEast,
            Direction::SouthWest,
            Direction::NorthWest,
        ]
        .map(|d| w.state().board().geometry().neighbor(plot(4), d).unwrap());
        for (city, kind, p) in [
            (abroad, DistrictKind::HolySite, holy),
            (home, DistrictKind::CommercialHub, commercial),
            (home, DistrictKind::TheaterSquare, theater),
        ] {
            w.claim_plot_for_city(city, p);
            complete(w, city, kind, p);
        }
        w.player_facts_mut(A)
            .unwrap()
            .civics
            .insert(CivicKind::EarlyEmpire.index());
        w.set_terrain(plot(4), Terrain::Plains, true);
        (spawn(w, A, UnitKind::Builder, 4), holy, adjacent)
    });
    let tile = |s: &GameState| economy::plot_yields(r, s, plot(4), Some(A));
    let tourism = |s: &GameState| c6_sim::progression::culture::player_tourism_per_turn(r, s, A);
    let base = tile(sim.state());
    let original = tourism(sim.state());
    let appeal = c6_sim::progression::parks::appeal(r, sim.state(), adjacent);
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Pairidaeza,
        }),
    )
    .unwrap();
    assert_eq!(tile(sim.state()) - base, Yields::whole(0, 0, 4, 0, 3, 0));
    assert_eq!(tourism(sim.state()), original);
    assert_eq!(
        c6_sim::progression::parks::appeal(r, sim.state(), adjacent),
        appeal + 1
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_facts_mut(A)
        .unwrap()
        .techs
        .insert(TechKind::Flight.index());
    assert_eq!(tourism(w.state()), original + 3);
    w.player_facts_mut(A)
        .unwrap()
        .civics
        .insert(CivicKind::DiplomaticService.index());
    assert_eq!(tourism(w.state()), original + 4);
    let id = w.state().board().district(holy).unwrap();
    w.edit_district(id, |d| d.pillaged = true);
    assert_eq!(tourism(w.state()), original + 3);
    w.set_improvement_pillaged(plot(4), true);
    assert_eq!(tourism(w.state()), original);
}
#[test]
fn pairidaeza_requires_early_empire_clear_land_and_no_adjacent_copy_even_if_pillaged() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 17);
        let unit = spawn(w, A, UnitKind::Builder, 4);
        let legal = |w: &WorldMut<'_>| {
            economy::can_build_improvement(r, w.state(), A, unit, ImprovementKind::Pairidaeza)
                .is_ok()
        };
        persia(w, A);
        assert!(!legal(w));
        w.player_facts_mut(A)
            .unwrap()
            .civics
            .insert(CivicKind::EarlyEmpire.index());
        assert!(legal(w));
        w.player_facts_mut(A).unwrap().leader = None;
        assert!(!legal(w));
        persia(w, A);
        w.set_terrain(plot(4), Terrain::Snow, false);
        assert!(!legal(w));
        w.set_terrain(plot(4), Terrain::Desert, true);
        assert!(legal(w));
        w.set_resource(plot(4), ResourceKind::Wheat);
        assert!(!legal(w));
        w.set_resource(plot(4), ResourceKind::NONE);
        w.claim_plot_for_city(home, plot(5));
        w.set_improvement(plot(5), ImprovementKind::Pairidaeza);
        w.set_improvement_pillaged(plot(5), true);
        assert!(!legal(w));
    });
}

#[test]
fn new_units_start_with_diplomatic_moves_while_existing_units_wait_for_refill() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        persia(w, A);
        let city = found(w, A, 2);
        found(w, B, 17);
        w.set_met(A, B);
        w.set_turn(4);
        w.begin_war(A, B, WarCause::Surprise);
        economy::complete_item(w, city, ProductionItem::Unit(UnitKind::Builder));
        let (_, u) = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::Builder)
            .unwrap();
        assert_eq!(u.movement, MovementPoints::from_whole(4));
        assert_eq!(u.movement_start, max_movement(r, w.state(), u.id));
    });
}
