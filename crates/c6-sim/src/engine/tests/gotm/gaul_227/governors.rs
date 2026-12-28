//! Closing appointments and promotion flags survive independently of the
//! project rates. The graphs count promotions and appointments separately.
use super::*;
use c6_core::CityId;
use c6_rules::{GovernorKind::*, GovernorPromotion::*};
use c6_state::governors::GovernorEvent::*;

pub(super) fn restore(pair: &Value, w: &mut WorldMut<'_>, cities: &[CityId]) {
    let roster = pair["governors"].as_array().unwrap();
    let titles = pair["graphs"]["GOVERNORTITLES"].as_array().unwrap();
    let governors = [Pingala, Liang, Moksha, Magnus, Reyna, Amani, Victor];
    w.player_mut(A)
        .unwrap()
        .set_governor_titles(titles.len() as u8);
    for (n, governor) in governors.into_iter().enumerate() {
        let row = &roster[n];
        assert_eq!(
            row["name"],
            [
                "EDUCATOR",
                "BUILDER",
                "CARDINAL",
                "RESOURCE_MANAGER",
                "MERCHANT",
                "AMBASSADOR",
                "DEFENDER"
            ][n]
        );
        assert_eq!(row["turn"], [32, 76, 91, 96, 120, 122, 126][n]);
        assert_eq!(row["plot"], [3427, 2924, 3338, 3131, 3096, 1498, 2176][n]);
        assert_eq!(row["turns"], governor.turns_to_establish());
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .can_appoint_governor(governor)
        );
        w.appoint_governor(A, governor);
    }
    // Restore earned titles in prerequisite order. The graphs do not
    // identify each promoted governor on the eleven intervening dates.
    for promotion in [
        Researcher,
        Connoisseur,
        Grants,
        SpaceInitiative,
        ZoningCommissioner,
        SurplusLogistics,
        Harbormaster,
        TaxCollector,
        Contractor,
        RenewableEnergy,
        Affluence,
    ] {
        assert!(
            w.state()
                .players()
                .get(A)
                .unwrap()
                .can_promote_governor(promotion)
        );
        w.promote_governor(A, promotion);
    }
    for (row, governor) in roster.iter().zip(governors) {
        let p = w.state().players().get(A).unwrap();
        assert_eq!(
            p.governor_title_count(governor) as usize,
            row["titles"].as_array().unwrap().len()
        );
        if governor == Amani {
            // The foreign host is absent from the project control.
            assert_eq!(row["owner"], 18);
            continue;
        }
        assert_eq!(row["owner"], 0);
        let city = cities
            .iter()
            .copied()
            .find(|&id| w.state().cities().get(id).unwrap().plot == PlotId::new(num(&row["plot"])))
            .unwrap();
        w.assign_governor(A, governor, city);
    }
    for _ in 0..5 {
        w.advance_governors(A);
    }
    let events = w
        .take_progress()
        .filter_map(|delta| match delta {
            c6_state::Delta::GovernorChanged { player: A, event }
                if !matches!(event, TitlesGranted(_)) =>
            {
                Some(event)
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    for (pair, g) in events.chunks_exact(2).zip(governors) {
        assert_eq!(pair, [BasePromotion(g), Appointed(g)]);
    }
    assert_eq!(
        events.iter().filter(|e| matches!(e, Appointed(_))).count(),
        roster.len()
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, BasePromotion(_) | Promoted(_)))
            .count(),
        titles.len()
    );
    assert_eq!(w.state().players().get(A).unwrap().governor_titles, 0);
}
