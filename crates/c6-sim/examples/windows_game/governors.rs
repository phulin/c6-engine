//! Windows records both the request and the calls it makes to the
//! governor manager. Execute the request once and verify the callbacks.
use super::{Check, Game, num, seat};
use c6_core::PlayerId;
use c6_rules::{GovernorKind as G, GovernorPromotion as P};
use c6_sim::{Command, ProgressionOrder as Order};
use serde_json::Value;

fn governor(i: u32) -> Check<G> {
    use G::*;
    [Victor, Amani, Moksha, Magnus, Liang, Pingala, Reyna]
        .get(i as usize)
        .copied()
        .ok_or_else(|| format!("unknown governor {i}"))
}

// The pinned XP2 table uses six rows per governor. The first is
// granted on appointment. The remaining five are chosen individually.
fn promotion(g: G, i: u32) -> Check<Option<P>> {
    use P::*;
    if governor(i / 6)? != g {
        return Err(format!("promotion {i} does not belong to {g:?}"));
    }
    let rows = match g {
        G::Victor => [
            GarrisonCommander,
            DefenseLogistics,
            Embrasure,
            AirDefenseInitiative,
            ArmsRaceProponent,
        ],
        G::Amani => [
            Emissary,
            Affluence,
            LocalInformants,
            ForeignInvestor,
            Puppeteer,
        ],
        G::Moksha => [
            GrandInquisitor,
            LayingOnOfHands,
            CitadelOfGod,
            PatronSaint,
            DivineArchitect,
        ],
        G::Magnus => [
            SurplusLogistics,
            Provision,
            Industrialist,
            BlackMarketeer,
            VerticalIntegration,
        ],
        G::Liang => [
            ZoningCommissioner,
            Aquaculture,
            ReinforcedMaterials,
            WaterWorks,
            ParksAndRecreation,
        ],
        G::Pingala => [Connoisseur, Researcher, Grants, Curator, SpaceInitiative],
        G::Reyna => [
            Harbormaster,
            ForestryManagement,
            TaxCollector,
            Contractor,
            RenewableEnergy,
        ],
    };
    Ok((i % 6).checked_sub(1).map(|j| rows[j as usize]))
}
impl Game {
    pub(super) fn governor_order(&mut self, actor: PlayerId, key: &str, a: &Value) -> Check<()> {
        let f = &a["fields"];
        let callback = a["name"] != "player_operation";
        let g = governor(num(if callback {
            &a["choice"]
        } else {
            &f["af5e1625"]
        }))?;
        let p = self.sim.state().players().get(actor).unwrap();
        let order = match key {
            "APPOINT_GOVERNOR" => Order::AppointGovernor { governor: g },
            "appoint_governor" if p.has_governor(g) => return Ok(()),
            "promote_governor" | "PROMOTE_GOVERNOR" => {
                let index = num(if callback {
                    &a["promotion"]
                } else {
                    &f["6d4bd4ea"]
                });
                let skill = promotion(g, index)?;
                if callback && p.governors.earned[g as usize] & skill.map_or(1, P::bit) != 0 {
                    return Ok(());
                }
                if callback {
                    return Err(format!("missing governor promotion {index}"));
                }
                Order::PromoteGovernor {
                    promotion: skill.ok_or("unexpected base promotion")?,
                }
            }
            "assign_governor" | "ASSIGN_GOVERNOR" => {
                let (owner, id) = if callback {
                    (&a["city_owner"], &a["city"])
                } else {
                    (&f["0483191c"], &f["e5f2cf9b"])
                };
                let current = p.governor_assignments[g as usize];
                // Standard 46, 162674. With no free post the AI sends
                // NO_PLAYER and an invalid city ID. There is no assignment
                // callback. Verify the governor is already unassigned.
                if owner == -1 || id == u32::MAX {
                    return if !callback
                        && owner == -1
                        && id == u32::MAX
                        && p.has_governor(g)
                        && current.is_none()
                    {
                        Ok(())
                    } else {
                        Err(format!(
                            "unexpected empty assignment for {g:?} ({owner}, {id})"
                        ))
                    };
                }
                let city = self.city(seat(num(owner)), num(id), None)?;
                if current == city {
                    return Ok(());
                }
                if callback {
                    return Err(format!("missing assignment of {g:?} to {city:?}"));
                }
                Order::AssignGovernor { governor: g, city }
            }
            _ => return Err(format!("unexpected {key} for {g:?}")),
        };
        self.issue(actor, Command::Progression(order))
    }
}

#[test]
fn empty_assignment_requires_an_appointed_governor_and_both_sentinels() {
    use c6_sim::Simulator;
    use serde_json::json;

    let sim = Simulator::new_stock(Default::default());
    let actor = sim.state().active_player();
    let request = |owner: i32, id: u32| {
        json!({
            "name":"player_operation",
            "fields":{"af5e1625":5, "0483191c":owner, "e5f2cf9b":id},
        })
    };
    let key = "ASSIGN_GOVERNOR";
    let empty = request(-1, u32::MAX);
    let mut game = Game::new(sim);
    assert!(game.governor_order(actor, key, &empty).is_err());
    let mut state = game.sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(actor).unwrap().set_governor_titles(1);
    w.appoint_governor(actor, G::Pingala);
    let mut game = Game::new(Simulator::from_snapshot(state));
    game.governor_order(actor, key, &empty).unwrap();
    assert_eq!(game.orders, 0);
    assert!(game.governor_order(actor, key, &request(-1, 0)).is_err());
    assert!(
        game.governor_order(actor, key, &request(0, u32::MAX))
            .is_err()
    );
    let callback = json!({
        "name":"assign_governor","choice":5,"city_owner":-1,"city":u32::MAX,
    });
    assert!(
        game.governor_order(actor, "assign_governor", &callback)
            .is_err()
    );
}
