//! T243 majority controls. City faith and contact are inputs, not reconstructed actions.
use super::*;
use crate::WorldMut;
use crate::state::Religion;
use crate::{
    diplomacy::opinion,
    progression::{
        boosts,
        religion::{self, benefits},
    },
};
use c6_core::{BeliefId, CityId, ReligionId};
use c6_rules::{ReligionKind, modifier::opinion::Opinion::AcceptedConversion};

fn register(w: &mut WorldMut<'_>, actor: u32, kind: ReligionKind) -> ReligionId {
    w.register_religion_with_identity(
        Religion {
            id: ReligionId::NONE,
            founder: PlayerId::new(actor),
            holy_city: CityId::NONE,
            founder_belief: BeliefId::NONE,
            follower_belief: BeliefId::NONE,
            worship: None,
            enhancer: None,
        },
        kind.identity(None).unwrap(),
    )
}

fn score(s: &GameState, a: u32, b: u32) -> i32 {
    s.diplomacy()
        .opinion(PlayerId::new(a), PlayerId::new(b), AcceptedConversion)
        .value
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_accepted_conversion() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    use ReligionKind::*;
    let mut religions = [None; 8];
    for (t, actor, kind) in [
        (25, 4, Orthodoxy),
        (36, 1, Shinto),
        (42, 6, Buddhism),
        (48, 2, Catholicism),
        (49, 7, Islam),
    ] {
        w.set_turn(t);
        religions[actor as usize] = Some(register(&mut w, actor, kind));
    }
    w.set_turn(243);
    // Local city slot order. Zero denotes no majority. Akhetaten changed
    // hands and belongs only to Mali in this final sample.
    for (seat, founders) in [
        (0, &[6, 6, 6, 6, 6, 6, 1, 0, 6, 2, 6, 2, 6, 0, 1, 2, 6][..]),
        (3, &[6, 6, 6, 6, 6, 6, 2, 6, 6, 6, 6]),
        (5, &[4, 4, 4, 7, 7, 4, 7, 4, 7, 7, 4]),
    ] {
        let owner = PlayerId::new(seat);
        let mut cities: Vec<_> = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| num(&c["owner"]) == seat && !(seat == 3 && num(&c["plot"]) == 3649))
            .collect();
        cities.sort_by_key(|c| num(&c["id"]) & 65535);
        assert_eq!(cities.len(), founders.len());
        for (record, &founder) in cities.into_iter().zip(founders) {
            let plot = PlotId::new(num(&record["plot"]));
            let unit = crate::world::spawn_unit(r, &mut w, owner, i.settler, plot, None);
            let city =
                crate::lifecycle::apply_found_city(r, i, &mut w, owner, unit, plot, String::new());
            if let Some(id) = religions[founder] {
                w.edit_city(city, |c| c.found_religion(id));
            }
        }
        for other in [1, 2, 4, 6, 7] {
            boosts::met(r, &mut w, owner, PlayerId::new(other));
        }
    }
    let s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    for (owner, founder) in [(0, 6), (3, 6), (5, 4)] {
        for other in [1, 2, 4, 6, 7] {
            assert_eq!(
                score(&s, owner, other),
                if other == founder { 5 } else { 0 }
            );
            assert_eq!(score(&s, other, owner), 0);
        }
    }
}

#[test]
fn accepted_conversion_changes_with_city_majority_contact_and_founding() {
    let (r, _) = stock_rules();
    let mut s = super::super::super::duel_cities::duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let [a, b, minor] = [0, 1, 2].map(PlayerId::new);
    let city = w.state().players().get(a).unwrap().capital;
    let other = w.state().players().get(minor).unwrap().capital;
    let id = register(&mut w, 1, ReligionKind::Buddhism);
    benefits::change(r, &mut w, city, |c| c.found_religion(id));
    assert_eq!(score(w.state(), 0, 1), 0);
    boosts::met(r, &mut w, b, a);
    assert_eq!(score(w.state(), 0, 1), 5);
    boosts::met(r, &mut w, b, minor);
    benefits::change(r, &mut w, other, |c| c.found_religion(id));
    assert_eq!(score(w.state(), 2, 1), 0);
    w.mark_defeated(b);
    opinion::religious_contact_changed(&mut w, b);
    assert_eq!(score(w.state(), 0, 1), 0);
    w.revive(b);
    opinion::religious_contact_changed(&mut w, b);
    assert_eq!(score(w.state(), 0, 1), 5);
    benefits::change(r, &mut w, city, |c| c.faiths.clear());
    assert_eq!(score(w.state(), 0, 1), 0);
    benefits::change(r, &mut w, city, |c| c.found_religion(id));
    assert_eq!(score(w.state(), 0, 1), 5);
    religion::define_religion(
        r,
        &mut w,
        a,
        ReligionKind::Shinto.identity(None).unwrap(),
        None,
    );
    assert_eq!(score(w.state(), 0, 1), 0);
}
