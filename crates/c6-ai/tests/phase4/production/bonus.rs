use super::*;
use c6_core::Yields;
use c6_sim::BuilderAction::HarvestResource;
use economy::actions::prepare_builder_action;

#[test]
fn production_bonuses_unlock_improvement_and_harvest() {
    let (r, ids) = stock_rules();
    for (kind, tech, improvement, terrain, hills, amount) in [
        (
            ids.deer,
            ids.animal_husbandry,
            ids.camp,
            Terrain::Tundra,
            false,
            Yields::whole(0, 21, 0, 0, 0, 0),
        ),
        (
            ids.copper,
            ids.mining,
            ids.mine,
            Terrain::Plains,
            true,
            Yields::whole(0, 0, 43, 0, 0, 0),
        ),
    ] {
        let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 17);
            let builder = spawn(w, A, ids.builder, 3);
            w.set_terrain(plot(3), terrain, hills);
            w.set_resource(plot(3), kind);
            assert!(economy::can_build_improvement(r, w.state(), A, builder, improvement).is_err());
            assert!(prepare_builder_action(r, w.state(), A, builder, HarvestResource).is_err());
            w.player_mut(A).unwrap().techs.insert(tech.index());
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
            Command::BuilderAction {
                builder,
                action: HarvestResource,
            },
        )
        .unwrap();
        assert_eq!(sim.state().board().resource(plot(3)), None);
        assert_eq!(sim.state().units().get(builder).unwrap().charges, 2);
    }
}

#[test]
fn camp_needs_game_and_its_upgrade_yields_require_an_active_improvement() {
    let (r, ids) = stock_rules();
    let (mut sim, builder) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let builder = spawn(w, A, ids.builder, 3);
        w.set_terrain(plot(3), Terrain::Tundra, false);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(ids.animal_husbandry.index());
        assert!(economy::can_build_improvement(r, w.state(), A, builder, ids.camp).is_err());
        w.set_resource(plot(3), ids.deer);
        builder
    });
    sim.execute(
        A,
        Command::ImproveTile {
            builder,
            improvement: ids.camp,
        },
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let yields = |w: &WorldMut<'_>| economy::plot_yields(r, w.state(), plot(3), Some(A));
    assert_eq!(yields(&w), Yields::whole(1, 1, 2, 0, 0, 0));
    let mut p = w.player_mut(A).unwrap();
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
    drop(p);
    assert_eq!(yields(&w), Yields::whole(2, 2, 4, 0, 0, 0));
    w.set_improvement_pillaged(plot(3), true);
    assert_eq!(yields(&w), Yields::whole(1, 1, 0, 0, 0, 0));
}

#[test]
fn hidden_niter_cannot_reveal_itself_through_flatland_mine_eligibility() {
    let (r, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        let builder = spawn(w, A, ids.builder, 3);
        w.set_resource(plot(3), ids.niter);
        w.player_mut(A).unwrap().techs.insert(ids.mining.index());
        let mine =
            |w: &WorldMut<'_>| economy::can_build_improvement(r, w.state(), A, builder, ids.mine);
        assert!(mine(w).is_err());
        let reveal = r.resource(ids.niter).reveal_tech.unwrap();
        w.player_mut(A).unwrap().techs.insert(reveal.index());
        assert_eq!(mine(w), Ok(plot(3)));
    });
}
