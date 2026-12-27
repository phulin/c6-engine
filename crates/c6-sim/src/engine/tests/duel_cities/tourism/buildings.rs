use super::*;
use c6_state::congress::{Resolution, Target, WorkObject};

#[test]
fn first_tourist_prefers_gardens_before_pyramids_until_their_record_falls_behind() {
    let (r, i) = stock_rules();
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
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.complete_wonder(i.pyramids, city, first);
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
    settle_tourism(r, &mut w, CHINA);
    assert_eq!(leader(w.state()), (second, 2, 2));
    w.set_wonder_pillaged(second, true);
    settle_tourism(r, &mut w, CHINA);
    assert_eq!(leader(w.state()), (first, 4, 2));
    w.set_wonder_pillaged(second, false);
    w.destroy_wonder(first);
    settle_tourism(r, &mut w, CHINA);
    // The historical leader wins this small tie even after destruction.
    assert_eq!(leader(checkpoint(w.state()).state()), (first, 4, 4));
}

#[test]
fn heritage_skips_suppressed_objects_before_counting_duplicate_artist_tourism_only() {
    let (r, _) = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    writer(&mut w, city);
    let plot = theater(&mut w, city);
    let museum = r
        .buildings
        .iter()
        .find(|b| b.collection == Collection::Dedicated(WorkKind::Art))
        .unwrap()
        .kind;
    economy::create_building(r, &mut w, city, museum);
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
    settle_tourism(r, &mut w, CHINA);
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
