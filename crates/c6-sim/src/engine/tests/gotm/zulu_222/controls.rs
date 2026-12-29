use super::*;

// The two Maize deposits in the opening are occupied by the Holy Site
// and Colosseum in the final map. Supply controlled improvements and
// demand to isolate the removal events inside PreCreate, before cleanup.
#[test]
fn gotm_222_maize_placement_redistributes_luxuries() {
    let (r, i) = stock_rules();
    let maize = r.resources.iter().find(|d| d.key == "maize").unwrap().kind;
    let colosseum = r
        .wonders
        .iter()
        .find(|d| d.key == "colosseum")
        .unwrap()
        .kind;
    let arena = r.buildings.iter().find(|d| d.key == "arena").unwrap().kind;
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        74 * 46,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let mut p = w.player_mut(actor).unwrap();
    p.set_leader(Some(Leader::Shaka));
    p.insert_tech(i.astrology);
    p.insert_tech(i.pottery);
    p.insert_civic(i.c_games_and_recreation);
    let [capital, _, _, _, host] = [1578, 1510, 1798, 2026, 1084].map(|n| {
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(n),
            String::new(),
        );
        w.edit_city(id, |c| c.population = 4);
        id
    });
    w.set_terrain(PlotId::new(1084), Terrain::Grassland, false);
    w.set_feature(PlotId::new(1084), Feature::Floodplains);
    let venue = PlotId::new(937);
    w.claim_plot_for_city(host, venue);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        host,
        ProductionItem::District {
            kind: i.entertainment_complex,
            plot: venue,
        },
    );
    economy::create_building(r, &mut w, host, arena);
    w.player_mut(actor)
        .unwrap()
        .free_luxuries_mut()
        .push((i.silk, 1));
    let grants =
        |s: &GameState| [capital, host].map(|id| s.cities().get(id).unwrap().luxury_amenities);
    for (plot, item) in [
        (
            PlotId::new(936),
            ProductionItem::District {
                kind: i.holy_site,
                plot: PlotId::new(936),
            },
        ),
        (
            PlotId::new(1011),
            ProductionItem::Wonder {
                kind: colosseum,
                plot: PlotId::new(1011),
            },
        ),
    ] {
        for farm in [None, Some(false), Some(true)] {
            let mut trial = s.clone();
            let mut w = trial.world_mut(&mut log);
            w.claim_plot_for_city(host, plot);
            w.set_terrain(plot, Terrain::Plains, false);
            w.set_resource(plot, maize);
            if let Some(pillaged) = farm {
                w.set_improvement(plot, i.farm);
                w.set_improvement_pillaged(plot, pillaged);
            }
            w.edit_city(host, |c| c.population = 1);
            economy::reconcile_luxury_amenities(r, &mut w);
            assert_eq!(grants(w.state()), [1, 0]);
            w.edit_city(host, |c| c.population = 10);
            economy::citizens::lock(r, &mut w, host, plot, 1);
            assert!(
                w.state()
                    .cities()
                    .get(host)
                    .unwrap()
                    .worked_plots
                    .contains(&plot)
            );
            order(&mut w, host, item);
            let b = w.state().board();
            assert_eq!(b.resource(plot), None);
            assert_eq!(b.improvement(plot), None);
            let c = w.state().cities().get(host).unwrap();
            assert!(!c.worked_plots.contains(&plot));
            assert!(!c.locked_plots.contains(&plot));
            assert_eq!(
                grants(w.state()),
                if farm.is_some() { [0, 1] } else { [1, 0] },
                "{item:?} {farm:?}"
            );
            assert!(
                !w.state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .allocation_resources
                    .iter()
                    .any(|entry| entry.kind == maize)
            );
        }
    }
}

// T109–110 records a two-person decline. Compare a single change
// with two losses without attributing either sequence to the player.
#[test]
fn gotm_222_capital_worker_locks_after_population_loss() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        74 * 46,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.player_mut(actor).unwrap().set_leader(Some(Leader::Shaka));
    let center = PlotId::new(1578);
    let id = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        actor,
        UnitId::NONE,
        center,
        String::new(),
    );
    let sites: Vec<_> = w
        .state()
        .board()
        .geometry()
        .city_plots(center)
        .filter(|&p| p != center)
        .take(7)
        .collect();
    w.edit_city(id, |c| c.population = 7);
    for &plot in &sites {
        w.claim_plot_for_city(id, plot);
        economy::citizens::lock(r, &mut w, id, plot, 1);
    }
    for (losses, remaining) in [(&[2u16][..], 6), (&[1, 1][..], 5)] {
        let mut trial = s.clone();
        let mut w = trial.world_mut(&mut log);
        for &loss in losses {
            crate::progression::religion::benefits::change(r, &mut w, id, |c| c.population -= loss);
        }
        let c = w.state().cities().get(id).unwrap();
        assert_eq!(c.population, 5);
        assert_eq!(c.locked_plots, sites[7 - remaining..]);
        assert_eq!(c.worked_plots, c.locked_plots);
        assert_eq!(
            economy::city_output_whole(r, w.state(), id)[0],
            2 + 2 * remaining as i32
        );
        // Compare immediate regrowth with the next full reassignment.
        // Only the single bulk loss left a sixth lock at population five.
        let mut branch = w.state().clone();
        let mut branch_log = DeltaLog::new();
        let mut growth = branch.world_mut(&mut branch_log);
        crate::progression::religion::benefits::change(r, &mut growth, id, |c| c.population += 1);
        let grown = growth.state().cities().get(id).unwrap();
        assert_eq!(grown.population, 6);
        assert_eq!(grown.locked_plots, c.locked_plots);
        assert_eq!(grown.worked_plots.len(), remaining + 1);
        assert_eq!(
            economy::city_output_whole(r, growth.state(), id)[0],
            4 + 2 * remaining as i32
        );
        economy::reassign_citizens(r, &mut growth, id);
        assert_eq!(
            growth.state().cities().get(id).unwrap().worked_plots.len(),
            6
        );
        economy::reassign_citizens(r, &mut w, id);
        let c = w.state().cities().get(id).unwrap();
        assert_eq!(c.locked_plots, sites[2..]);
        assert_eq!(c.worked_plots, c.locked_plots);
    }
}

// T65. The final map identifies Etemenanki at 2606. Supply a second
// site on the capital's floodplain and isolate the reassignment timing.
#[test]
fn gotm_222_losing_wonder_keeps_workers_until_activation() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Desert),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let kind = r
        .wonders
        .iter()
        .find(|d| d.key == "etemenanki")
        .unwrap()
        .kind;
    let site = PlotId::new(1653);
    let job = PlotId::new(1577);
    w.set_terrain(job, Terrain::Desert, true);
    let [(a, capital), (b, rival)] = [
        (1578, site, Feature::Floodplains),
        (2532, PlotId::new(2606), Feature::Marsh),
    ]
    .map(|(center, plot, feature)| {
        let owner = w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            74 * 46,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
        w.player_mut(owner).unwrap().insert_tech(i.writing);
        w.set_terrain(plot, Terrain::Grassland, false);
        w.set_feature(plot, feature);
        let id = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            owner,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
        order(&mut w, id, ProductionItem::Wonder { kind, plot });
        (owner, id)
    });
    let rt = SimRuntime::rebuild(w.state());
    for (credit, loss) in [(0, false), (99, false), (100, true)] {
        let mut branch = w.state().clone();
        let mut deltas = DeltaLog::new();
        let mut trial = branch.world_mut(&mut deltas);
        trial.set_active_player(a);
        economy::credit_production(r, &mut trial, &rt, capital, credit);
        trial.set_active_player(b);
        economy::credit_production(r, &mut trial, &rt, rival, 22000);
        let p = trial.state().players().get(a).unwrap();
        assert_eq!(p.wonders_lost_plots.len(), usize::from(loss));
        assert_eq!(
            trial
                .state()
                .cities()
                .get(capital)
                .unwrap()
                .production_salvage,
            if loss { 50 } else { 0 }
        );
    }
    w.set_active_player(a);
    economy::credit_production(r, &mut w, &rt, capital, 16199);
    assert_eq!(w.state().cities().get(capital).unwrap().worked_plots, [job]);
    w.set_active_player(b);
    economy::credit_production(r, &mut w, &rt, rival, 22000);
    assert_eq!(w.state().wonder_city(kind), Some(rival));
    let c = w.state().cities().get(capital).unwrap();
    assert!(c.wonder_districts.is_empty());
    assert_eq!(c.production_salvage, 8050);
    assert_eq!(c.worked_plots, [job]);
    w.set_active_player(a);
    w.player_mut(a).unwrap().insert_tech(i.pottery);
    order(&mut w, capital, ProductionItem::Building(i.granary));
    let rt = SimRuntime::rebuild(w.state());
    economy::settle_city_activation(r, &mut w, &rt, capital);
    let c = w.state().cities().get(capital).unwrap();
    assert_eq!(c.production_salvage, 0);
    assert_eq!(c.worked_plots, [site]);
    assert_eq!(c.food_stored, 100);
}

#[test]
fn gotm_222_first_activation_allocates_even_without_strategic_deposits() {
    let (r, i) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(74, 46, true, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let actor = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        74 * 46,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    w.player_mut(actor).unwrap().set_leader(Some(Leader::Shaka));
    let found = |w: &mut c6_state::WorldMut<'_>, n| {
        crate::lifecycle::apply_found_city(
            r,
            i,
            w,
            actor,
            UnitId::NONE,
            PlotId::new(n),
            String::new(),
        )
    };
    found(&mut w, 1578);
    found(&mut w, 1510);
    w.player_mut(actor).unwrap().free_luxuries_mut().extend([
        (i.wine, 1),
        (i.silk, 1),
        (
            r.resources.iter().find(|d| d.key == "marble").unwrap().kind,
            1,
        ),
        (
            r.resources.iter().find(|d| d.key == "coffee").unwrap().kind,
            1,
        ),
    ]);
    economy::reconcile_luxury_amenities(r, &mut w);
    let city = found(&mut w, 1798);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), -1);
    let before = economy::growth_forecast(r, w.state(), city).unwrap();
    economy::collect_strategic_resources(r, &mut w, actor);
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 3);
    let after = economy::growth_forecast(r, w.state(), city).unwrap();
    assert_eq!(before.surplus_q8, after.surplus_q8);
    assert!(before.change_q8 < after.change_q8);
}

// The T164 Neighborhood covers the T7 village. The site record survives,
// so vary when the plot owner learns Natural History, including transfer.
#[test]
fn gotm_222_neighborhood_over_antiquity() {
    use c6_rules::Era;
    use c6_state::archaeology::{Record, Source};
    let (r, i) = stock_rules();
    let a = r.archaeology.unwrap();
    let plot = PlotId::new(58 + 21 * 74);
    let d = r
        .districts
        .iter()
        .find(|d| d.key == "neighborhood")
        .unwrap();
    for visible in [true, false] {
        let mut s = GameState::new(
            1,
            1,
            500,
            Board::new(74, 46, true, Terrain::Plains),
            r.wonders.len(),
        );
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let [zulu, old] = [0, 1].map(|_| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                PlayerKind::Major,
                74 * 46,
                r.techs.len(),
                r.civics.len(),
                r.units.len(),
                r.resources.len(),
                i.chiefdom,
            ))
        });
        w.player_mut(zulu).unwrap().set_leader(Some(Leader::Shaka));
        w.player_mut(zulu).unwrap().insert_civic(a.history);
        w.player_mut(old)
            .unwrap()
            .insert_civic(d.prereq_civic.unwrap());
        let record = Record {
            plot,
            source: Source::Village,
            actor: old,
            era: Era::Industrial,
            opponent: None,
        };
        w.edit_archaeology(|data| data.sites.push(record));
        w.set_resource(plot, a.antiquity);
        let center = PlotId::new(1762);
        w.set_resource(center, a.antiquity);
        let city = crate::lifecycle::apply_found_city(
            r,
            i,
            &mut w,
            old,
            UnitId::NONE,
            center,
            String::new(),
        );
        w.claim_plot_for_city(city, plot);
        assert_eq!(w.state().board().resource(center), Some(a.antiquity));
        let item = ProductionItem::District { kind: d.kind, plot };
        order(&mut w, city, item);
        if visible {
            w.player_mut(old).unwrap().insert_civic(a.history);
        }
        assert_eq!(w.state().board().resource(plot), Some(a.antiquity));
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(
            economy::credit_production(r, &mut w, &rt, city, 100000),
            Some(item)
        );
        assert_eq!(
            w.state().board().resource(plot),
            (!visible).then_some(a.antiquity)
        );
        let saved = serde_json::to_vec(w.state()).unwrap();
        let mut restored: GameState = serde_json::from_slice(&saved).unwrap();
        let mut w = restored.world_mut(&mut log);
        crate::lifecycle::ownership::transfer(r, &mut w, city, zulu, 100);
        assert_eq!(w.state().board().resource(plot), None);
        assert_eq!(w.state().board().resource(center), None);
        assert_eq!(w.state().archaeology().site(plot), Some(record));
        assert!(w.state().archaeology().excavations.is_empty());
    }
}
