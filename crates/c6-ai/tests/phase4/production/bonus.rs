use super::*;
use c6_core::Yields;
use c6_core::{ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_sim::BuilderAction::HarvestResource;
use c6_sim::UnitOrder;
use economy::actions::prepare_builder_action;

#[test]
fn production_bonuses_unlock_improvement_and_harvest() {
    let r = stock_rules();
    for (kind, tech, improvement, terrain, hills, amount) in [
        (
            ResourceKind::Deer,
            TechKind::AnimalHusbandry,
            ImprovementKind::Camp,
            Terrain::Tundra,
            false,
            Yields::whole(0, 21, 0, 0, 0, 0),
        ),
        (
            ResourceKind::Copper,
            TechKind::Mining,
            ImprovementKind::Mine,
            Terrain::Plains,
            true,
            Yields::whole(0, 0, 43, 0, 0, 0),
        ),
    ] {
        let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 17);
            let builder = spawn(w, A, UnitKind::Builder, 3);
            w.set_terrain(plot(3), terrain, hills);
            w.set_resource(plot(3), kind);
            assert!(economy::can_build_improvement(r, w.state(), A, builder, improvement).is_err());
            assert!(prepare_builder_action(r, w.state(), A, builder, HarvestResource).is_err());
            w.edit_player_facts(A, |facts| facts.techs.insert(tech.index()));
            assert_eq!(
                economy::can_build_improvement(r, w.state(), A, builder, improvement),
                Ok(plot(3))
            );
            assert_eq!(
                prepare_builder_action(r, w.state(), A, builder, HarvestResource)
                    .unwrap()
                    .yields,
                amount
            );
            builder
        });
        sim.execute(
            A,
            Command::Unit(UnitOrder::BuilderAction {
                builder,
                action: HarvestResource,
            }),
        )
        .unwrap();
        assert_eq!(sim.state().board().resource(plot(3)), None);
        assert_eq!(sim.state().units().get(builder).unwrap().charges, 2);
    }
}

#[test]
fn camp_needs_game_and_its_upgrade_yields_require_an_active_improvement() {
    let r = stock_rules();
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let builder = spawn(w, A, UnitKind::Builder, 3);
        w.set_terrain(plot(3), Terrain::Tundra, false);
        w.edit_player_facts(A, |facts| {
            facts.techs.insert(TechKind::AnimalHusbandry.index())
        });
        assert!(
            economy::can_build_improvement(r, w.state(), A, builder, ImprovementKind::Camp)
                .is_err()
        );
        w.set_resource(plot(3), ResourceKind::Deer);
        builder
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Camp,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let yields = |w: &WorldMut<'_>| economy::plot_yields(r, w.state(), plot(3), Some(A));
    assert_eq!(yields(&w), Yields::whole(1, 1, 2, 0, 0, 0));
    w.edit_player_facts(A, |p| {
        p.civics.insert(
            r.civics
                .iter()
                .find(|c| c.key == "mercantilism")
                .unwrap()
                .kind
                .index(),
        );
        p.techs.insert(
            r.techs
                .iter()
                .find(|t| t.key == "synthetic_materials")
                .unwrap()
                .kind
                .index(),
        );
    });
    assert_eq!(yields(&w), Yields::whole(2, 2, 4, 0, 0, 0));
    w.set_improvement_pillaged(plot(3), true);
    assert_eq!(yields(&w), Yields::whole(1, 1, 0, 0, 0, 0));
}

#[test]
fn hidden_niter_cannot_reveal_itself_through_flatland_mine_eligibility() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let builder = spawn(w, A, UnitKind::Builder, 3);
        w.set_resource(plot(3), ResourceKind::Niter);
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::Mining.index()));
        let mine = |w: &WorldMut<'_>| {
            economy::can_build_improvement(r, w.state(), A, builder, ImprovementKind::Mine)
        };
        assert!(mine(w).is_err());
        let reveal = r.resource(ResourceKind::Niter).reveal_tech.unwrap();
        w.edit_player_facts(A, |facts| facts.techs.insert(reveal.index()));
        assert_eq!(mine(w), Ok(plot(3)));
    });
}

fn resource(key: &str) -> c6_core::ResourceKind {
    stock_rules()
        .resources
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

#[test]
fn natural_catalog_uses_stock_order_while_preserving_existing_ids() {
    let r = stock_rules();
    let mut counts = [0; 4];
    assert_eq!(r.distribution.len(), 46);
    let mut seen = std::collections::HashSet::new();
    for d in &r.distribution {
        let res = r.resource(d.kind);
        assert!(seen.insert(d.kind));
        counts[res.class as usize] += 1;
        assert_eq!(
            res.harvest.is_some(),
            res.class == c6_rules::ResourceClass::Bonus
        );
        assert_eq!(res.sea_resource, d.sea_frequency > 0);
    }
    assert_eq!(counts, [11, 28, 7, 0]);
    assert_eq!(r.distribution[2].kind, ResourceKind::Copper);
    assert_eq!(r.distribution[4].kind, ResourceKind::Deer);
    let lux: Vec<_> = r.congress_luxuries().collect();
    assert_eq!(lux.len(), 28);
    assert_eq!(lux[0], resource("citrus"));
    assert_eq!(lux.last(), Some(&resource("honey")));
    assert!(!lux.contains(&ResourceKind::Jeans));
    assert_eq!(
        r.resource(resource("maize")).harvest.unwrap().tech,
        TechKind::Pottery
    );
}

#[test]
fn resource_sites_distinguish_features_lakes_shores_starts_and_wonder_exclusions() {
    use c6_rules::Feature::*;
    use c6_sim::world::can_place_resource;
    let r = stock_rules();
    let distribution = |k| *r.distribution.iter().find(|d| d.kind == k).unwrap();
    let p = plot(3);
    scenario(&[PlayerKind::Major; 2], |w| {
        let can = |w: &WorldMut<'_>, k| can_place_resource(w.state(), p, distribution(k));
        w.set_terrain(p, Terrain::Grassland, true);
        assert!(can(w, ResourceKind::Copper));
        w.set_feature(p, Woods);
        assert!(!can(w, ResourceKind::Copper));
        assert!(can(w, ResourceKind::Deer));
        w.set_feature(p, Floodplains);
        assert!(!can(w, ResourceKind::Wheat));
        assert!(can(w, resource("rice")));
        w.set_terrain(p, Terrain::Plains, false);
        assert!(can(w, ResourceKind::Wheat));
        assert!(!can(w, resource("rice")));
        w.set_terrain(p, Terrain::Coast, false);
        w.set_feature(p, Lake);
        assert!(can(w, ResourceKind::Fish));
        assert!(!can(w, resource("whales")));
        w.set_feature(p, None);
        assert!(can(w, resource("whales")));
        assert!(can(w, resource("amber")));
        for n in w.state().board().geometry().neighbors_raw(p) {
            w.set_terrain(n, Terrain::Coast, false);
        }
        assert!(!can(w, resource("amber")));
        w.set_feature(p, Reef);
        assert!(can(w, resource("turtles")));
        assert!(can(w, ResourceKind::Fish));
        assert!(!can(w, resource("crabs")));
        w.edit_player(A, |player| player.start_plot = Some(p));
        assert!(!can(w, ResourceKind::Fish));
        w.edit_player(A, |player| player.start_plot = Option::None);
        w.set_resource(p, ResourceKind::Fish);
        assert!(!can(w, resource("turtles")));
        w.set_resource(p, ResourceKind::NONE);
        w.set_natural_wonder(
            plot(4),
            c6_core::NaturalWonderKind::new(
                r.natural_wonders
                    .iter()
                    .position(|n| n.name == "Torres del Paine")
                    .unwrap() as u16,
            ),
        );
        assert!(!can(w, ResourceKind::Fish));
    });
}

#[test]
fn amber_and_oil_use_water_improvements_only_at_sea() {
    let r = stock_rules();
    let amber = resource("amber");
    let rig = r.resource(ResourceKind::Oil).improvement_on(Terrain::Coast);
    let owned = |s: &GameState| {
        economy::luxuries::supply(r, s, s.players().get(A).unwrap(), amber)
            .unwrap()
            .domestic
    };
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let p = plot(3);
        w.set_resource(p, amber);
        w.set_feature(p, c6_rules::Feature::Woods);
        w.set_improvement(p, ImprovementKind::Mine);
        assert_eq!(owned(w.state()), 1);
        w.set_feature(p, c6_rules::Feature::None);
        w.set_terrain(p, Terrain::Coast, false);
        assert_eq!(owned(w.state()), 0);
        w.set_improvement(p, ImprovementKind::FishingBoats);
        assert_eq!(owned(w.state()), 1);
        w.set_improvement_pillaged(p, true);
        assert_eq!(owned(w.state()), 0);
        let q = plot(1);
        w.set_terrain(q, Terrain::Coast, false);
        w.set_resource(q, ResourceKind::Oil);
        let builder = spawn(w, A, UnitKind::Builder, 1);
        w.edit_unit(builder, |u| u.embarked = true);
        let can = |w: &WorldMut<'_>, k| economy::can_build_improvement(r, w.state(), A, builder, k);
        w.edit_player_facts(A, |facts| {
            facts
                .techs
                .insert(r.resource(ResourceKind::Oil).reveal_tech.unwrap().index())
        });
        assert!(can(w, ImprovementKind::OilWell).is_err());
        assert!(can(w, rig).is_err());
        w.edit_player_facts(A, |facts| {
            facts
                .techs
                .insert(r.improvement(rig).prereq_tech.unwrap().index())
        });
        assert_eq!(can(w, rig), Ok(q));
        w.set_improvement(q, rig);
        economy::collect_strategic_resources(w, A);
        assert_eq!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .strategic_amount(ResourceKind::Oil),
            3
        );
        w.set_improvement_pillaged(q, true);
        economy::collect_strategic_resources(w, A);
        assert_eq!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .strategic_amount(ResourceKind::Oil),
            3
        );
    });
}
