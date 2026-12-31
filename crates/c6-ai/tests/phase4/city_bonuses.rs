use super::*;
use PlayerKind::{CityState as Minor, Major};
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, ResourceKind, WonderKind};
use c6_rules::{Alliance, Channel, CityState, GreatPersonClass as GP, TargetKind};
use c6_sim::{modifiers::Evaluation, progression::great_people::settle_great_people};

fn effect(w: &mut WorldMut<'_>, pid: PlayerId, identity: CityState) {
    w.set_met(A, pid);
    w.set_city_state_identity(pid, Some(identity));
    w.add_envoys(A, pid, 3);
}
fn science(w: &WorldMut<'_>, city: CityId) -> i32 {
    Evaluation::for_city(w.state(), city)
        .sum_yields(TargetKind::City, Channel::LocalYieldPercent)
        .science
}

#[test]
fn geneva_distinguishes_major_wars_from_minor_wars_and_economic_sharing() {
    let d = PlayerId::new(3);
    scenario(&[Major, Major, Minor, Minor], |w| {
        let home = found(w, A, 2);
        found(w, B, 11);
        effect(w, C, CityState::Geneva);
        assert_eq!(science(w, home), 15);
        w.set_war(A, d, true);
        assert_eq!(science(w, home), 15);
        w.set_war(A, B, true);
        assert_eq!(science(w, home), 0);
        w.set_war(A, B, false);
        w.add_envoys(B, C, 3);
        assert_eq!(science(w, home), 0);
        w.add_envoys(B, C, 1);
        super::pacts::agreement(w, A, B, Some(Alliance::Economic));
        w.set_alliance_points(A, B, 959);
        assert_eq!(science(w, home), 0);
        w.set_alliance_points(A, B, 960);
        assert_eq!(science(w, home), 15);
        w.add_congress_resolution(c6_sim::state::congress::Resolution {
            target: c6_sim::state::congress::Target::CityStates(
                c6_rules::CityStateCategory::Scientific,
            ),
            support: false,
        });
        assert_eq!(science(w, home), 0);
    });
}

#[test]
fn taruga_counts_distinct_visible_resources_with_intact_local_improvements() {
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 4);
        let other = found(w, A, 12);
        effect(w, C, CityState::Taruga);
        for x in [3, 5] {
            w.set_resource(plot(x), ResourceKind::Iron);
            w.set_improvement(plot(x), ImprovementKind::Mine);
        }
        w.set_resource(plot(4), ResourceKind::Horses);
        assert_eq!(science(w, home), 0);
        for k in [ResourceKind::Iron, ResourceKind::Horses] {
            w.reveal_resource(A, k);
        }
        assert_eq!(science(w, home), 5);
        assert_eq!(science(w, other), 0);
        let nearby = PlotId::new(plot(4).index() as u32 + 24);
        w.set_resource(nearby, ResourceKind::Horses);
        w.set_improvement(nearby, ImprovementKind::Pasture);
        assert_eq!(science(w, home), 10);
        w.set_improvement_pillaged(nearby, true);
        w.set_improvement_pillaged(plot(3), true);
        assert_eq!(science(w, home), 5);
        w.set_improvement_pillaged(plot(5), true);
        assert_eq!(science(w, home), 0);
    });
}

#[test]
fn vilnius_uses_only_highest_alliance_and_only_theater_adjacency() {
    let d = PlayerId::new(3);
    scenario(&[Major, Major, Minor, Major], |w| {
        let home = found(w, A, 4);
        effect(w, C, CityState::Vilnius);
        for (x, kind) in [(3, DistrictKind::TheaterSquare), (5, DistrictKind::Campus)] {
            economy::complete_item(
                w,
                home,
                c6_sim::state::ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
        }
        let pct = |w: &WorldMut<'_>, x| {
            let mut ctx = Evaluation::for_city(w.state(), home);
            ctx.plot = Some(plot(x));
            ctx.sum_i32(TargetKind::City, Channel::DistrictAdjacencyPercent)
        };
        assert_eq!(pct(w, 3), 0);
        super::pacts::agreement(w, A, B, Some(Alliance::Military));
        super::pacts::agreement(w, A, d, Some(Alliance::Research));
        for (points, n) in [(319, 50), (320, 100), (960, 150)] {
            w.set_alliance_points(A, B, points);
            assert_eq!(pct(w, 3), n);
            assert_eq!(pct(w, 5), 0);
        }
    });
}

#[test]
fn bologna_grants_points_by_first_building_not_by_district_or_second_tier() {
    scenario(&[Major, Major, Minor], |w| {
        let home = found(w, A, 2);
        effect(w, C, CityState::Bologna);
        for k in [
            BuildingKind::Library,
            BuildingKind::University,
            BuildingKind::Barracks,
            BuildingKind::Workshop,
            BuildingKind::Shrine,
            BuildingKind::Market,
            BuildingKind::Lighthouse,
            BuildingKind::Amphitheater,
        ] {
            w.add_city_building(home, k);
        }
        settle_great_people(w, A);
        let earned = w.state().players().get(A).unwrap().gp_earned;
        w.add_envoys(B, C, 3);
        settle_great_people(w, A);
        let baseline = w.state().players().get(A).unwrap().gp_earned;
        for class in GP::ALL {
            assert_eq!(
                earned[class as usize],
                baseline[class as usize] + if class == GP::Comandante { 0 } else { 100 },
                "{class:?}"
            );
        }
        w.pillage_building(home, BuildingKind::Amphitheater);
        w.remove_envoys(B, C, 1);
        settle_great_people(w, A);
        let without = w.state().players().get(A).unwrap().gp_earned;
        for class in [GP::Writer, GP::Artist, GP::Musician] {
            assert_eq!(without[class as usize], 0);
        }
    });
}

#[test]
fn brussels_and_hong_kong_use_item_specific_q8_and_apply_to_chops() {
    use c6_sim::state::ProductionItem::*;
    let r = stock_rules();
    let project = r
        .projects
        .iter()
        .find(|p| p.key == "bread_and_circuses")
        .unwrap();
    for (item, bonus) in [
        (
            Wonder {
                kind: WonderKind::Oracle,
                plot: plot(3),
            },
            38,
        ),
        (Project(project.kind), 51),
        (Building(BuildingKind::Monument), 0),
    ] {
        let (mut sim, city) = scenario(&[Major, Major, Minor, Minor], |w| {
            let city = found(w, A, 2);
            found(w, B, 18);
            found(w, C, 7);
            found(w, PlayerId::new(3), 12);
            effect(w, C, CityState::Brussels);
            effect(w, PlayerId::new(3), CityState::HongKong);
            w.set_terrain(plot(3), Terrain::Grassland, true);
            w.grant_civic(A, r.wonder(WonderKind::Oracle).prereq_civic.unwrap());
            economy::complete_item(
                w,
                city,
                District {
                    kind: project.district,
                    plot: plot(1),
                },
            );
            city
        });
        sim.execute(
            A,
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            }),
        )
        .unwrap();
        assert!(sim.state().has_city_state_bonus(A, CityState::Brussels));
        assert!(sim.state().has_city_state_bonus(A, CityState::HongKong));
        let mut s = sim.snapshot();
        economy::credit_production(
            &mut s.world_mut(&mut c6_sim::SimRuntime::setup()),
            city,
            100,
        );
        let q = s.cities().get(city).unwrap().queue[0];
        assert_eq!(q.progress * 64 + i32::from(q.fraction), 25 * (256 + bonus));
        if bonus > 0 {
            let minor = if matches!(item, Wonder { .. }) {
                C
            } else {
                PlayerId::new(3)
            };
            let mut lost = s.clone();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = lost.world_mut(&mut context);
            w.set_met(B, minor);
            w.add_envoys(B, minor, 2);
            w.set_envoys_available(B, 1);
            c6_sim::diplomacy::apply_send_envoy(&mut w, B, minor);
            economy::credit_production(&mut w, city, 100);
            let q = w.state().cities().get(city).unwrap().queue[0];
            assert_eq!(
                q.progress * 64 + i32::from(q.fraction),
                25 * (256 + bonus + 255)
            );
        }
        if matches!(item, Wonder { .. }) {
            let card = r.policies.iter().find(|d| d.key == "corvee").unwrap().kind;
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            w.add_active_policy(A, card);
            economy::credit_production(&mut w, city, 100);
            let q = w.state().cities().get(city).unwrap().queue[0];
            // Brussels and Corvée each add 38 ticks to distinct factors.
            assert_eq!(
                q.progress * 64 + i32::from(q.fraction),
                25 * (294 + 294 * 294 / 256)
            );
        }
    }
}

#[test]
fn johannesburg_stacks_after_industrialization_and_counts_each_type_once() {
    let r = stock_rules();
    let industrialization = r
        .techs
        .iter()
        .find(|d| d.key == "industrialization")
        .unwrap()
        .kind;
    scenario(&[Major, Major, Minor], |w| {
        let city = found(w, A, 4);
        let other = found(w, A, 14);
        let production = |w: &WorldMut<'_>, city| {
            Evaluation::for_city(w.state(), city)
                .sum_yields(TargetKind::City, Channel::YieldFlat)
                .production
        };
        let before = production(w, city);
        let outside = production(w, other);
        for x in [3, 5] {
            w.set_resource(plot(x), ResourceKind::Wheat);
            w.set_improvement(plot(x), ImprovementKind::Farm);
        }
        let iron = PlotId::new(4 * 24 + 4);
        w.set_resource(iron, ResourceKind::Iron);
        w.set_improvement(iron, ImprovementKind::Mine);
        effect(w, C, CityState::Johannesburg);
        assert_eq!(production(w, city) - before, 100);
        w.reveal_resource(A, ResourceKind::Iron);
        assert_eq!(production(w, city) - before, 200);
        w.grant_tech(A, industrialization);
        assert_eq!(production(w, city) - before, 400);
        assert_eq!(production(w, other), outside);
        w.set_improvement_pillaged(iron, true);
        assert_eq!(production(w, city) - before, 200);
    });
}
#[path = "city_bonuses/local.rs"]
mod local;
#[path = "city_bonuses/religion.rs"]
mod religion;
#[path = "city_bonuses/resources.rs"]
mod resources;
#[path = "city_bonuses/trade.rs"]
mod routes;
#[path = "city_bonuses/sites.rs"]
mod sites;
