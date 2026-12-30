//! Stock ballot collection and removal effects on the two-seat map.
use super::*;
use c6_core::{BuildingKind, DistrictKind};
use c6_core::{EntityId, ResourceKind};

fn submit(sim: &mut Simulator, id: PlayerId) {
    checkpoint(sim, id, Command::Congress(SubmitTurn));
    checkpoint(sim, id, Command::EndTurn);
}

fn strip(s: &mut GameState, kind: ResourceKind) {
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for index in 0..w.state().board().plot_count() {
        let plot = PlotId::from_index(index);
        if w.state().board().resource(plot) == Some(kind) {
            w.set_resource(plot, ResourceKind::NONE);
        }
    }
}

fn open(mut s: GameState, turn: u32, seed: u64) -> Simulator {
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(turn);
    *w.gameplay_rng() = StockRng::from_seed(seed);
    congress::advance(&mut w);
    assert_eq!(w.state().rng().gameplay.call_count(), 3);
    restore(&s)
}

#[test]
fn luxury_defaults_and_ties_keep_the_first_ballot_order_but_a_proposal_requires_live_resources() {
    let r = stock_rules();
    let mut s = opening();
    let kinds: Vec<_> = r
        .congress_luxuries()
        .filter(|&k| {
            (0..s.board().plot_count())
                .any(|i| s.board().resource(PlotId::from_index(i)) == Some(k))
        })
        .collect();
    assert!(kinds.len() >= 3);
    // The first regular draw omits Luxury. Its validator has not run yet.
    let mut sim = open(s, 121, 1);
    assert!(!sim.state().congress().agenda.contains(&Issue::Luxury));
    for actor in [A, B] {
        submit(&mut sim, actor);
    }
    s = sim.snapshot();
    strip(&mut s, kinds[0]);
    let mut sim = open(s, 151, 0);
    let targets: Vec<_> = kinds[1..].iter().copied().map(Target::Luxury).collect();
    assert_eq!(view(&sim, A).congress_targets(Issue::Luxury), targets);
    for actor in [A, B] {
        submit(&mut sim, actor);
    }
    assert_eq!(sim.state().congress().outcome(targets[0]), Some(true));

    // The last copy disappears before the repeat. The second draw can
    // repeat the previous issue, and Qin can still vote for the lost kind.
    s = sim.snapshot();
    strip(&mut s, kinds[1]);
    let mut sim = open(s, 181, 3);
    assert_eq!(view(&sim, B).congress_targets(Issue::Luxury), targets);
    assert!(
        sim.validate(A, &ballot(Target::Luxury(kinds[0]), true))
            .is_err()
    );
    for (actor, target) in [(A, targets[1]), (B, targets[0])] {
        checkpoint(
            &mut sim,
            actor,
            Command::Congress(VoteResolution {
                choice: Resolution {
                    target,
                    support: false,
                },
                votes: 2,
            }),
        );
        submit(&mut sim, actor);
    }
    assert_eq!(sim.state().congress().outcome(targets[0]), Some(false));
    let decision = view(&sim, A)
        .congress_review()
        .find(|d| d.outcome.target == targets[0])
        .unwrap();
    assert_eq!(decision.totals(), (0, 4));
    s = sim.snapshot();
    for &kind in &kinds[2..] {
        strip(&mut s, kind);
    }
    let mut sim = open(s, 211, 3);
    assert!(!sim.state().congress().agenda.contains(&Issue::Luxury));
    for actor in [A, B] {
        submit(&mut sim, actor);
    }
    assert_eq!(sim.state().congress().outcome(targets[0]), None);
}

#[test]
fn plant_ban_discards_build_and_repair_credit_and_promotes_the_next_order_in_agenda_order() {
    let r = stock_rules();
    for repair in [false, true] {
        let mut s = opening();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_world_era(Era::Modern);
        w.set_turn(300);
        w.set_active_player(B);
        let city = capital(w.state(), B);
        let plot = nearby(w.state(), city, 1, 1);
        for item in [
            ProductionItem::District {
                kind: DistrictKind::IndustrialZone,
                plot,
            },
            ProductionItem::Building(BuildingKind::Workshop),
            ProductionItem::Building(BuildingKind::Factory),
        ] {
            economy::complete_item(&mut w, city, item);
        }
        let build = ProductionItem::Building(BuildingKind::CoalPowerPlant);
        let item = if repair {
            economy::complete_item(&mut w, city, build);
            w.pillage_building(city, BuildingKind::CoalPowerPlant);
            ProductionItem::RepairBuilding(BuildingKind::CoalPowerPlant)
        } else {
            build
        };
        w.player_mut(B).unwrap().techs.insert(
            r.building(BuildingKind::CoalPowerPlant)
                .prereq_tech
                .unwrap()
                .index(),
        );
        let mut sim = restore(&s);
        checkpoint(
            &mut sim,
            B,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        );
        let monument = ProductionItem::Building(BuildingKind::Monument);
        checkpoint(
            &mut sim,
            B,
            Command::City(CityOrder::Produce {
                append: true,
                city,
                item: monument,
            }),
        );
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut context);
        w.edit_city(city, |c| {
            c.queue[0].progress = 123;
            c.queue[0].fraction = 12;
        });
        assert_eq!(
            w.state()
                .cities()
                .get(city)
                .unwrap()
                .construction_plot(BuildingKind::CoalPowerPlant),
            Some(plot)
        );
        w.set_active_player(A);
        w.set_turn(301);
        w.congress_mut().agenda = vec![Issue::GlobalEnergyTreaty, Issue::UrbanDevelopment];
        let mut sim = restore(&s);
        for actor in [A, B] {
            checkpoint(
                &mut sim,
                actor,
                ballot(Target::PowerPlant(BuildingKind::CoalPowerPlant), true),
            );
            checkpoint(
                &mut sim,
                actor,
                ballot(Target::District(DistrictKind::CityCenter), false),
            );
        }
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(c.queue[0].item, monument);
        assert_eq!(c.construction_plot(BuildingKind::CoalPowerPlant), None);
        assert_eq!(c.has_building(BuildingKind::CoalPowerPlant), repair);
        assert!(!c.suspended.iter().any(|o| o.item == item));
        assert!(economy::can_produce(r, sim.state(), city, item).is_err());

        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut context);
        w.set_turn(331);
        w.congress_mut().agenda = vec![Issue::TradeTreaty];
        let mut sim = restore(&s);
        for actor in [A, B] {
            submit(&mut sim, actor);
        }
        let mut s = sim.snapshot();
        s.world_mut(&mut context).set_active_player(B);
        let mut sim = restore(&s);
        checkpoint(
            &mut sim,
            B,
            Command::City(CityOrder::Produce {
                append: false,
                city,
                item,
            }),
        );
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            c.queue[0].cost,
            r.building(BuildingKind::CoalPowerPlant).cost * 100
        );
        assert!(!c.queue[0].has_progress());
        assert_eq!(
            c.construction_plot(BuildingKind::CoalPowerPlant),
            Some(plot)
        );
    }
}
