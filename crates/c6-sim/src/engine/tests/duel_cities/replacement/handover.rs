//! Seed-one Duel with developed land staged around a second Chinese city.
use super::grants::{assault, settlement};
use super::*;
use crate::state::MomentKey;
use crate::{BuilderAction, diplomacy::loyalty::Rebellion, lifecycle::ownership};
use c6_core::{ImprovementKind, ResourceKind};
use c6_core::{TechKind, UnitKind};
use c6_rules::Feature;

fn clear(w: &mut WorldMut<'_>, plot: PlotId) {
    w.set_feature(plot, Feature::None);
    w.set_resource(plot, ResourceKind::NONE);
    w.set_terrain(plot, Terrain::Plains, false);
}

fn build(builder: UnitId, improvement: ImprovementKind) -> Command {
    Command::Unit(UnitOrder::ImproveTile {
        builder,
        improvement,
    })
}

fn worker(builder: UnitId, action: BuilderAction) -> Command {
    Command::Unit(UnitOrder::BuilderAction { builder, action })
}

fn iron(s: &GameState, actor: PlayerId) -> i32 {
    let r = stock_rules();
    economy::stockpile::accumulation(r, s, s.players().get(actor).unwrap())
        [ResourceKind::Iron.index()]
}

#[test]
fn the_wall_falls_but_an_iron_mine_triggers_research_before_its_damage_returns() {
    let r = stock_rules();
    let (mut s, city, mut ring) = settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let wall = r
        .improvements
        .iter()
        .find(|d| d.build_in_line)
        .unwrap()
        .kind;
    for t in [
        TechKind::Masonry,
        TechKind::Castles,
        TechKind::Flight,
        TechKind::BronzeWorking,
    ] {
        w.player_mut(CHINA).unwrap().techs.insert(t.index());
    }
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::BronzeWorking.index());
    for &p in &ring {
        clear(&mut w, p);
    }
    let adjacent = ring
        .iter()
        .position(|&p| w.state().board().geometry().is_adjacent(ring[0], p))
        .unwrap();
    ring.swap(1, adjacent);
    let [one, two] = [ring[0], ring[1]];
    assert!(w.state().board().geometry().is_adjacent(one, two));
    let builders = [one, two].map(|p| spawn_unit(&mut w, CHINA, UnitKind::Builder, p, None));
    let mut sim = ready(s);
    let tourism = |s: &GameState| culture::city_tourism_per_turn(r, s, city).unwrap();
    let initial = tourism(sim.state());
    for builder in builders {
        replay(&mut sim, build(builder, wall));
    }
    assert_eq!(tourism(sim.state()), initial + 4);
    assert_eq!(combat::terrain_defense_bonus(r, sim.state(), one), 4);
    assert_eq!(
        sim.state()
            .units()
            .get(builders[0])
            .unwrap()
            .fortified_turns,
        2
    );

    // The iron mine is last in descending plot order. Its construction
    // signal sees three mines, then the old pillage flag comes back.
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    for builder in builders {
        w.remove_unit(builder);
    }
    let ore = *ring[2..5].iter().min().unwrap();
    for &p in &ring[2..5] {
        w.set_terrain(p, Terrain::Plains, true);
        w.set_improvement(p, ImprovementKind::Mine);
    }
    w.set_resource(ore, ResourceKind::Iron);
    w.set_improvement_pillaged(ore, true);
    w.set_war(ROME, CHINA, true);
    let mut sim = assault(s, city, ring[5], ROME);
    let s = sim.state();
    assert!(s.pending_capture().is_some());
    for p in [one, two] {
        assert_eq!(s.board().improvement(p), None);
    }
    assert_eq!(combat::terrain_defense_bonus(r, s, one), 0);
    assert_eq!(tourism(s), 0);
    let rome = s.players().get(ROME).unwrap();
    for tech in [
        TechKind::Wheel,
        TechKind::IronWorking,
        TechKind::Apprenticeship,
    ] {
        assert!(rome.tech_boosts.contains(tech.index()), "{tech:?}");
    }
    assert!(
        rome.civic_boosts
            .contains(c6_core::CivicKind::Craftsmanship.index())
    );
    assert_eq!(s.board().improvement_owner(ore), Some(ROME));
    assert!(s.board().is_improvement_pillaged(ore));
    assert_eq!(iron(s, ROME), 0);
    let mut razed = ready(sim.snapshot());
    replay(&mut razed, decide(city, CaptureDisposition::Raze));
    assert_eq!(razed.state().board().owner(ore), None);
    assert_eq!(razed.state().board().improvement_owner(ore), None);
    assert_eq!(razed.state().board().improvement(ore), None);

    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    let builder = spawn_unit(&mut w, ROME, UnitKind::Builder, ore, None);
    let mut sim = ready(s);
    replay(&mut sim, worker(builder, BuilderAction::RepairImprovement));
    assert_eq!(
        iron(sim.state(), ROME),
        r.resource(ResourceKind::Iron).extraction
    );
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.remove_unit(builder);
    let center = w.state().cities().get(city).unwrap().plot;
    let garrison = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.plot == center)
        .unwrap()
        .0;
    w.remove_unit(garrison);
    let sim = assault(s, city, ring[5], CHINA);
    assert_eq!(iron(sim.state(), ROME), 0);
    assert_eq!(
        iron(sim.state(), CHINA),
        r.resource(ResourceKind::Iron).extraction
    );
    assert_eq!(sim.state().board().improvement_owner(ore), Some(CHINA));
    assert_eq!(sim.state().board().improvement(one), None);
}

#[test]
fn descending_restoration_excludes_prior_pillages_and_reconnects_mountain_links() {
    let (mut s, city, mut ring) = settlement();
    ring.sort_unstable();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for &p in &ring {
        clear(&mut w, p);
    }
    for &p in &ring[3..] {
        w.set_terrain(p, Terrain::Plains, true);
        w.set_improvement(p, ImprovementKind::Mine);
    }
    w.set_improvement_pillaged(ring[5], true);
    let low = ring[0];
    let high = ring[1];
    for p in [low, high] {
        w.set_terrain(p, Terrain::Mountain, false);
        w.set_improvement(p, ImprovementKind::MountainTunnel);
    }
    ownership::transfer(&mut w, city, ROME, 100);
    let s = w.state();
    assert!(
        !s.players()
            .get(ROME)
            .unwrap()
            .tech_boosts
            .contains(TechKind::Apprenticeship.index())
    );
    assert!(!s.history().contains(&(ROME, MomentKey::MountainTunnel)));
    assert_eq!(
        s.board()
            .mountain_changes()
            .map(|(p, _, on)| (p, on))
            .collect::<Vec<_>>(),
        [
            (low, true),
            (high, true),
            (high, false),
            (low, false),
            (high, true),
            (low, true)
        ]
    );
    let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
    for &p in &[low, high, ring[5]] {
        assert_eq!(w.state().board().improvement_owner(p), Some(free));
    }
    assert!(w.state().board().is_improvement_pillaged(ring[5]));
    assert!(
        !w.state()
            .history()
            .contains(&(free, MomentKey::MountainTunnel))
    );
}

#[test]
fn occupying_a_neutral_legion_fort_transfers_its_sight_on_romes_activation() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let b = w.state().board();
    let g = b.geometry();
    let home = w
        .state()
        .cities()
        .get(capital(w.state(), ROME))
        .unwrap()
        .plot;
    let plot = g
        .neighborhood(home, 10)
        .find(|&p| {
            g.distance(home, p) >= 7
                && b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.natural_wonder(p).is_none()
                && !b.has_camp(p)
                && !b.has_goody(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap();
    clear(&mut w, plot);
    let fort = r
        .improvements
        .iter()
        .find(|d| d.neutral_site && d.exclusive_builder.is_some())
        .unwrap();
    let legion = spawn_unit(&mut w, ROME, fort.exclusive_builder.unwrap(), plot, None);
    let mut sim = ready(s);
    replay(&mut sim, build(legion, fort.kind));
    assert_eq!(sim.state().units().get(legion).unwrap().fortified_turns, 2);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.remove_unit(legion);
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    let guard = spawn_unit(&mut w, CHINA, UnitKind::Warrior, plot, None);
    let mut sim = ready(s);
    for _ in 0..sim.state().players().len() {
        assert_eq!(sim.state().board().improvement_owner(plot), Some(ROME));
        assert!(
            sim.state()
                .players()
                .get(ROME)
                .unwrap()
                .visible
                .contains(plot.index())
        );
        replay(&mut sim, Command::ForceEndTurn);
        if sim.state().active_player() == ROME {
            break;
        }
    }
    assert_eq!(sim.state().active_player(), ROME);
    assert_eq!(sim.state().board().owner(plot), None);
    assert_eq!(sim.state().board().improvement_owner(plot), Some(CHINA));
    assert!(
        !sim.state()
            .players()
            .get(ROME)
            .unwrap()
            .visible
            .contains(plot.index())
    );
    assert_eq!(combat::terrain_defense_bonus(r, sim.state(), plot), 4);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.remove_unit(guard);
    w.set_active_player(CHINA);
    let builder = spawn_unit(&mut w, CHINA, UnitKind::Builder, plot, None);
    let mut sim = ready(s);
    replay(&mut sim, worker(builder, BuilderAction::RemoveImprovement));
    assert_eq!(sim.state().board().improvement_owner(plot), None);
    assert!(!sim.state().board().outside_improvements().contains(&plot));
}

#[test]
fn a_new_suzerain_can_repair_the_old_suzerains_mine_but_the_city_cannot_transfer_it() {
    let r = stock_rules();
    let mut s = duel();
    let minor = PlayerId::new(3);
    let city = capital(&s, minor);
    let c = s.cities().get(city).unwrap();
    let p = *c
        .territory
        .iter()
        .find(|&&p| p != c.plot && !s.units().iter().any(|(_, u)| u.plot == p))
        .unwrap();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for player in [minor, ROME, CHINA] {
        w.player_mut(player)
            .unwrap()
            .techs
            .insert(TechKind::BronzeWorking.index());
        if player != minor {
            w.set_met(player, minor);
        }
    }
    w.add_envoys(ROME, minor, 3);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::Mining.index());
    clear(&mut w, p);
    w.set_terrain(p, Terrain::Plains, true);
    w.set_resource(p, ResourceKind::Iron);
    let builder = spawn_unit(&mut w, ROME, UnitKind::Builder, p, None);
    let mut sim = ready(s);
    replay(&mut sim, build(builder, ImprovementKind::Mine));
    assert_eq!(
        iron(sim.state(), minor),
        r.resource(ResourceKind::Iron).extraction
    );
    assert_eq!(sim.state().board().improvement_owner(p), Some(ROME));
    assert!(sim.state().board().outside_improvements().contains(&p));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_improvement_pillaged(p, true);
    w.add_envoys(CHINA, minor, 5);
    assert_eq!(w.state().suzerain(minor), Some(CHINA));
    w.remove_unit(builder);
    let former = spawn_unit(&mut w, ROME, UnitKind::Builder, p, None);
    assert!(
        economy::actions::prepare_builder_action(
            r,
            w.state(),
            ROME,
            former,
            BuilderAction::RepairImprovement
        )
        .is_err()
    );
    assert!(
        economy::actions::prepare_builder_action(
            r,
            w.state(),
            ROME,
            former,
            BuilderAction::RemoveImprovement
        )
        .is_ok()
    );
    w.remove_unit(former);
    w.set_active_player(CHINA);
    let worker_id = spawn_unit(&mut w, CHINA, UnitKind::Builder, p, None);
    let mut sim = ready(s);
    replay(
        &mut sim,
        worker(worker_id, BuilderAction::RepairImprovement),
    );
    assert_eq!(sim.state().board().improvement_owner(p), Some(ROME));
    assert_eq!(
        iron(sim.state(), minor),
        r.resource(ResourceKind::Iron).extraction
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.remove_unit(worker_id);
    ownership::transfer(&mut w, city, ROME, 100);
    let b = w.state().board();
    assert_eq!(b.owner(p), Some(ROME));
    assert_eq!(b.improvement_owner(p), None);
    assert_eq!(b.improvement(p), None);
    assert!(!b.outside_improvements().contains(&p));
}

#[test]
fn congress_bomb_rebuilds_a_damaged_mine_but_cannot_copy_qins_wall() {
    use crate::state::congress::{Resolution, Target};
    let r = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let rome = capital(w.state(), ROME);
    ownership::transfer(&mut w, city, ROME, 100);
    let china = capital(w.state(), CHINA);
    let wall = r
        .improvements
        .iter()
        .find(|d| d.build_in_line)
        .unwrap()
        .kind;
    let site = ring[0];
    let mut adjacent = ring
        .iter()
        .copied()
        .filter(|&p| w.state().board().geometry().is_adjacent(site, p));
    let ore = adjacent.next().unwrap();
    let segment = adjacent.next().unwrap();
    w.transfer_territory(china, ore);
    w.transfer_territory(china, segment);
    for p in [site, ore, segment] {
        clear(&mut w, p);
    }
    w.set_improvement(segment, wall);
    w.set_resource(ore, ResourceKind::Iron);
    w.set_improvement(ore, ImprovementKind::Mine);
    w.set_improvement_pillaged(ore, true);
    w.player_mut(ROME)
        .unwrap()
        .techs
        .insert(TechKind::BronzeWorking.index());
    w.congress_mut().resolutions.push(Resolution {
        target: Target::Borders(ROME),
        support: true,
    });
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Campus,
            plot: site,
        },
    );
    let s = w.state();
    assert_eq!(s.board().city_owner(segment), Some(city));
    assert_eq!(s.board().improvement(segment), None);
    assert_eq!(s.board().improvement_owner(ore), Some(ROME));
    assert!(s.board().is_improvement_pillaged(ore));
    assert!(
        s.players()
            .get(ROME)
            .unwrap()
            .tech_boosts
            .contains(TechKind::IronWorking.index())
    );
    // An ordinary same-player transfer never reconstructs the mine.
    w.transfer_territory(rome, ore);
    assert!(w.state().board().is_improvement_pillaged(ore));
}

#[test]
fn liberation_rebuilds_the_resort_and_roman_fort_without_granting_an_era_moment() {
    use crate::state::intelligence::{Contact, Gossip};
    let r = stock_rules();
    let mut s = duel();
    let minor = PlayerId::new(3);
    let city = capital(&s, minor);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(CHINA, ROME);
    w.set_met(ROME, minor);
    ownership::transfer(&mut w, city, CHINA, 100);
    let c = w.state().cities().get(city).unwrap();
    let mut plots = c.territory.iter().copied().filter(|&p| p != c.plot);
    let resort = plots.next().unwrap();
    let fort = plots.next().unwrap();
    let resort_kind = r
        .improvements
        .iter()
        .find(|d| d.seaside_resort)
        .unwrap()
        .kind;
    let fort_kind = r
        .improvements
        .iter()
        .find(|d| d.neutral_site && d.exclusive_builder.is_some())
        .unwrap()
        .kind;
    w.set_improvement(resort, resort_kind);
    w.set_improvement(fort, fort_kind);
    w.set_improvement_pillaged(resort, true);
    w.intelligence_mut().record(
        CHINA,
        ROME,
        Contact {
            since: 1,
            level: 3,
            source: None,
            citizen: None,
        },
    );
    ownership::transfer(&mut w, city, ROME, 50);
    assert!(
        w.state()
            .intelligence()
            .pending
            .iter()
            .any(|g| g.subject == ROME && g.kind == Gossip::Resort && g.plot == Some(resort))
    );
    assert!(
        !w.state()
            .history()
            .contains(&(ROME, MomentKey::SeasideResort))
    );
    w.set_pending_capture(Some(crate::state::PendingCapture {
        city,
        previous_owner: CHINA,
    }));
    let mut sim = ready(s);
    replay(&mut sim, decide(city, CaptureDisposition::Liberate));
    let s = sim.state();
    for (p, kind) in [(resort, resort_kind), (fort, fort_kind)] {
        assert_eq!(s.board().improvement(p), Some(kind));
        assert_eq!(s.board().improvement_owner(p), Some(minor));
    }
    assert!(s.board().is_improvement_pillaged(resort));
    assert!(!s.history().contains(&(minor, MomentKey::SeasideResort)));
}

#[test]
fn siege_discards_secondary_sites_then_recapture_reseeds_only_the_original_repair() {
    let r = stock_rules();
    let (mut s, city, ring) = settlement();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [a, b] = [ring[0], ring[1]];
    for p in [a, b] {
        clear(&mut w, p);
        w.set_terrain(p, Terrain::Desert, false);
    }
    for owner in [ROME, CHINA] {
        w.player_mut(owner)
            .unwrap()
            .techs
            .insert(TechKind::Masonry.index());
        w.player_mut(owner)
            .unwrap()
            .techs
            .insert(TechKind::BronzeWorking.index());
    }
    let kind = c6_core::WonderKind::Pyramids;
    w.complete_wonder(kind, city, a);
    economy::wonders::set_damage(&mut w, a, true);
    let mut sim = ready(s);
    let order = Command::City(CityOrder::Construct {
        city,
        request: crate::state::ConstructionRequest::Wonder {
            kind,
            plot: Some(b),
        },
        append: false,
    });
    replay(&mut sim, order.clone());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    economy::credit_production(&mut w, city, 410);
    for p in [a, b] {
        w.set_resource(p, ResourceKind::Iron);
        w.set_fallout(p, 4);
    }
    w.set_war(ROME, CHINA, true);
    let mut sim = assault(s, city, ring[5], ROME);
    assert_eq!(sim.state().fallout(a), 0);
    assert_eq!(sim.state().fallout(b), 4);
    assert_eq!(
        iron(sim.state(), ROME),
        r.resource(ResourceKind::Iron).extraction
    );
    assert!(sim.state().board().wonder_site(b).is_none());
    let mut razed = ready(sim.snapshot());
    replay(&mut razed, decide(city, CaptureDisposition::Raze));
    assert_eq!(iron(razed.state(), ROME), 0);
    assert!(razed.state().wonder_ever_built(kind));
    assert_eq!(razed.state().wonder_city(kind), None);
    assert!(!razed.state().board().wonder_pillaged(kind));
    replay(&mut sim, decide(city, CaptureDisposition::Keep));
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_resource(b, ResourceKind::NONE);
    w.set_fallout(b, 0);
    let mut sim = ready(s);
    replay(&mut sim, order.clone());
    assert!(sim.state().board().wonder_site(b).is_none());
    assert_eq!(sim.state().cities().get(city).unwrap().queue[0].cost, 5500);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    economy::credit_production(&mut w, city, 2900);
    let center = w.state().cities().get(city).unwrap().plot;
    let unit = w
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.plot == center)
        .unwrap()
        .0;
    w.remove_unit(unit);
    let mut sim = assault(s, city, ring[5], CHINA);
    replay(&mut sim, order);
    let front = sim.state().cities().get(city).unwrap().queue[0];
    assert_eq!((front.cost, front.progress), (5500, 0));
    assert_eq!(iron(sim.state(), ROME), 0);
    assert_eq!(
        iron(sim.state(), CHINA),
        r.resource(ResourceKind::Iron).extraction
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    assert_eq!(
        economy::credit_production(&mut w, city, 5500),
        Some(front.item)
    );
    assert_eq!(w.state().operating_wonder_city(kind), Some(city));
    assert_eq!(w.state().board().wonder(a), Some(kind));
    assert!(!w.state().board().has_structure(b));
}
