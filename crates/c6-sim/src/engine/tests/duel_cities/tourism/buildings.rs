use super::*;
use crate::state::congress::{Resolution, Target, WorkObject};
use c6_core::WonderKind;

#[test]
fn first_tourist_prefers_gardens_before_pyramids_until_their_record_falls_behind() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let c = s.cities().get(city).unwrap();
    let mut sites = c.territory.iter().copied().filter(|&p| p != c.plot);
    let first = sites.next().unwrap();
    let second = sites.next().unwrap();
    let gardens = r
        .wonders
        .iter()
        .find(|w| w.key == "hanging_gardens")
        .unwrap()
        .kind;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.complete_wonder(WonderKind::Pyramids, city, first);
    w.complete_wonder(gardens, city, second);
    w.set_met(ROME, CHINA);
    w.player_mut(ROME).unwrap().set_lifetime_culture(20_000);
    w.player_mut(CHINA).unwrap().cumulative_tourism_mut()[0] = 396;
    let leader = |s: &GameState| {
        let rows = &s.players().get(CHINA).unwrap().tourism.locations;
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].visitors, rows[1].visitors), (1, 0));
        (rows[0].plot, rows[0].lifetime, rows[1].lifetime)
    };
    settle_tourism(&mut w, CHINA);
    assert_eq!(leader(w.state()), (second, 2, 2));
    w.set_wonder_pillaged(second, true);
    settle_tourism(&mut w, CHINA);
    assert_eq!(leader(w.state()), (first, 4, 2));
    w.set_wonder_pillaged(second, false);
    w.destroy_wonder(first);
    settle_tourism(&mut w, CHINA);
    // The historical leader wins this small tie even after destruction.
    assert_eq!(leader(checkpoint(w.state()).state()), (first, 4, 4));
}

#[test]
fn heritage_skips_suppressed_objects_before_counting_duplicate_artist_tourism_only() {
    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    writer(&mut w, city);
    let plot = theater(&mut w, city);
    let museum = r
        .buildings
        .iter()
        .find(|b| b.collection == Collection::Dedicated(WorkKind::Art))
        .unwrap()
        .kind;
    economy::create_building(&mut w, city, museum);
    let artist = individuals()
        .find(|(p, _)| {
            p.works()
                == [
                    Object::Art(Artwork::Religious),
                    Object::Art(Artwork::Sculpture),
                    Object::Art(Artwork::Sculpture),
                ]
        })
        .unwrap()
        .0;
    let original = create(&mut w, plot, artist);
    assert_eq!(original.slot.venue, Venue::Building(museum));
    w.edit_works(city, |works| {
        for index in [2, 1] {
            let mut other = original;
            other.authorship.as_mut().unwrap().id.ordinal = index;
            other.slot.index = index;
            works.push(other);
        }
    });
    let output = |s: &GameState| works::owner_output(r, s, s.cities().get(city).unwrap());
    let (base, tourism) = output(w.state());
    assert_eq!(tourism, 2 + 2 + 1 + 1);
    w.edit_congress(|c| {
        c.resolutions.push(Resolution {
            target: Target::Heritage(WorkObject::Religious),
            support: false,
        })
    });
    // One sculpture earns full tourism while both still suffer the culture penalty.
    assert_eq!(output(w.state()), (base, 2 + 2 + 1));
    w.pillage_building(city, museum);
    assert_eq!(output(w.state()), (base, 5));
    settle_tourism(&mut w, CHINA);
    assert_eq!(
        w.state()
            .players()
            .get(CHINA)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|row| row.plot == plot)
            .unwrap()
            .lifetime,
        3
    );
    w.edit_congress(|c| c.resolutions.clear());
    assert_eq!(output(checkpoint(w.state()).state()), (base, 6));
}

#[test]
fn mixed_district_ties_follow_placement_across_construction_damage_and_transfer() {
    use crate::state::WonderSite;
    use c6_rules::Terrain;

    let r = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let c = s.cities().get(city).unwrap();
    let plots: Vec<_> = c
        .territory
        .iter()
        .copied()
        .filter(|&p| p != c.plot)
        .collect();
    // Place wonders in reverse territory order, on either side of the Water Park.
    let (campus, first, port, second, abandoned) =
        (plots[0], plots[4], plots[1], plots[3], plots[2]);
    let building = |key| r.buildings.iter().find(|b| b.key == key).unwrap();
    let pool = building("aquatics_center");
    let wheel = building("ferris_wheel");
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for p in [first, port, second, abandoned] {
        w.set_terrain(p, Terrain::Coast, false);
    }
    let district = |w: &mut WorldMut<'_>, kind, plot| {
        economy::complete_item(w, city, ProductionItem::District { kind, plot });
    };
    let start = |w: &mut WorldMut<'_>, kind, plot| {
        w.place_wonder_site(WonderSite {
            kind,
            city,
            plot,
            connections: [None; 2],
        })
    };
    district(&mut w, c6_core::DistrictKind::Campus, campus);
    let d = w.state().board().district(campus).unwrap();
    w.edit_district(d, |d| d.pillaged = true);
    start(&mut w, WonderKind::Pyramids, first);
    district(&mut w, pool.district, port);
    economy::create_building(&mut w, city, wheel.kind);
    economy::create_building(&mut w, city, pool.kind);
    let slot = |s: &GameState, owner, plot| {
        s.players()
            .get(owner)
            .unwrap()
            .district_slot(s.board().district(plot).unwrap())
            .unwrap()
    };
    assert_eq!(
        slot(w.state(), CHINA, port),
        slot(w.state(), CHINA, campus) + 2
    );
    start(&mut w, WonderKind::Oracle, second);
    start(&mut w, WonderKind::Stonehenge, abandoned);
    w.set_met(ROME, CHINA);
    w.player_mut(ROME).unwrap().set_lifetime_culture(100_000);
    w.player_mut(CHINA)
        .unwrap()
        .competition_rewards_mut()
        .campus_tourism = 2;
    w.player_mut(CHINA).unwrap().cumulative_tourism_mut()[0] = 390;
    let mut s = checkpoint(w.state()).snapshot();
    let mut w = s.world_mut(&mut context);
    let history = |s: &GameState, owner| {
        s.players()
            .get(owner)
            .unwrap()
            .tourism
            .locations
            .iter()
            .map(|row| (row.plot, row.lifetime, row.visitors))
            .collect::<Vec<_>>()
    };
    assert_eq!(player_tourism_per_turn(r, w.state(), CHINA), 10);
    settle_tourism(&mut w, CHINA);
    assert_eq!(
        history(w.state(), CHINA),
        [
            (campus, 2, 1),
            (first, 2, 0),
            (port, 2, 0),
            (second, 2, 0),
            (abandoned, 2, 0)
        ]
    );
    // Finish in the opposite order. The damaged buildings contribute
    // nothing in the later wonder pass, preserving the district tie.
    for (kind, plot) in [(WonderKind::Oracle, second), (WonderKind::Pyramids, first)] {
        w.complete_wonder(kind, city, plot);
        w.set_wonder_pillaged(plot, true);
    }
    w.remove_district(d);
    assert_eq!(player_tourism_per_turn(r, w.state(), CHINA), 8);
    let mut s = checkpoint(w.state()).snapshot();
    let mut w = s.world_mut(&mut context);
    lifecycle::ownership::transfer(&mut w, city, ROME, 100);
    assert!(w.state().board().wonder_site(abandoned).is_none());
    let center = w.state().cities().get(city).unwrap().plot;
    assert_eq!(
        slot(w.state(), ROME, port),
        slot(w.state(), ROME, center) + 2
    );
    assert_eq!(player_tourism_per_turn(r, w.state(), ROME), 6);
    settle_tourism(&mut w, ROME);
    let sim = checkpoint(w.state());
    assert_eq!(
        history(sim.state(), ROME),
        [(first, 2, 0), (port, 2, 0), (second, 2, 0)]
    );
    assert_eq!(history(sim.state(), CHINA)[0], (campus, 2, 1));
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}
