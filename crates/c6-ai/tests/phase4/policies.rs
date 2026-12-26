//! XP2 RemoveData deletes five policy types (cascading to Policies) and two
//! ObsoletePolicies pairs. Exercise both the view and the command validator.
use super::*;
use c6_rules::{PolicyRestriction, PolicySlotKind};

#[test]
fn expansion_removals_survive_civic_unlocks_and_leave_other_cards_active() {
    let (r, _) = stock_rules();
    let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        let mut p = w.player_mut(A).unwrap();
        p.government = r
            .governments
            .iter()
            .find(|g| g.key == "democracy")
            .unwrap()
            .kind;
        for key in [
            "civil_service",
            "mercenaries",
            "class_struggle",
            "ideology",
            "suffrage",
            "globalization",
            "the_enlightenment",
        ] {
            p.civics
                .insert(r.civics.iter().find(|c| c.key == key).unwrap().kind.index());
        }
    });
    let available = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .available_policies();
    let deleted = [
        "meritocracy",
        "sack",
        "arsenal_of_democracy",
        "police_state",
        "patriotic_war",
    ];
    for def in &r.policies {
        let removed = deleted.contains(&def.key.as_str());
        assert_eq!(
            def.restriction == PolicyRestriction::Removed,
            removed,
            "{}",
            def.key
        );
        if removed || matches!(def.key.as_str(), "finest_hour" | "liberalism") {
            assert_eq!(available.contains(&def.kind), !removed, "{}", def.key);
            assert_eq!(
                sim.validate(
                    A,
                    &Command::SetPolicies {
                        policies: vec![def.kind]
                    }
                )
                .is_ok(),
                !removed,
                "{}",
                def.key
            );
        }
    }
}

#[test]
fn great_person_cards_consume_wildcards_in_stock_governments() {
    let (r, _) = stock_rules();
    assert_eq!(
        r.policies
            .iter()
            .filter(|p| p.slot == PolicySlotKind::GreatPerson)
            .count(),
        12
    );
    let inspiration = r.policies.iter().find(|p| p.key == "inspiration").unwrap();
    assert_eq!(inspiration.slot, PolicySlotKind::GreatPerson);
    for (government, allowed) in [("chiefdom", false), ("oligarchy", true)] {
        let (sim, _) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 20);
            let mut p = w.player_mut(A).unwrap();
            p.government = r
                .governments
                .iter()
                .find(|g| g.key == government)
                .unwrap()
                .kind;
            p.civics.insert(inspiration.prereq_civic.unwrap().index());
        });
        let cmd = Command::SetPolicies {
            policies: vec![inspiration.kind],
        };
        assert_eq!(sim.validate(A, &cmd).is_ok(), allowed);
    }
}
