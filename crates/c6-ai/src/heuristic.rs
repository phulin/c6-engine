//! Fast heuristic major-player policy operating strictly through `PlayerView`.

use crate::Policy;
use c6_core::{BuildingKind, UnitKind};
use c6_core::{PlayerId, PlotId, Rng, UnitId};

use c6_sim::state::{PlayerKind, ProductionItem};
use c6_sim::{
    CityOrder, CombatOrder, CultureOrder, DiplomacyOrder, MovementOrder, ProgressionOrder,
    ReligionOrder, UnitOrder,
};
use c6_sim::{Command, Obligation};
use c6_view::PlayerView;

#[derive(Clone, Debug, Default)]
pub struct HeuristicPolicy {
    turn_key: (u32, PlayerId),
    acted_units: Vec<UnitId>,
    policies_set_turn: u32,
}

impl HeuristicPolicy {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Policy for HeuristicPolicy {
    fn choose_command(&mut self, view: &PlayerView<'_>, rng: &mut Rng) -> Command {
        let key = (view.turn(), view.actor());
        if self.turn_key != key {
            self.turn_key = key;
            self.acted_units.clear();
        }

        // 1. Resolve mandatory obligations first (Tech, Civic, City Production).
        for ob in view.iter_obligations() {
            match ob {
                // Only the human participant receives first-meeting selections.
                Obligation::AnswerFirstMeeting(_) | Obligation::DiplomaticSession { .. } => {
                    continue;
                }
                Obligation::ChooseArtifactPlayer(_) => {
                    if let Some(player) = view.artifact_player_choices().next() {
                        return Command::Culture(CultureOrder::ChooseArtifactPlayer { player });
                    }
                }
                Obligation::EscapeSpy(spy) => {
                    if let Some(route) = view.spy_escape_routes(spy).next() {
                        return Command::Espionage(c6_sim::espionage::Order::Escape { spy, route });
                    }
                }
                Obligation::SubmitCongress => {
                    return Command::Congress(c6_sim::CongressOrder::SubmitTurn);
                }
                Obligation::Vote(issue) => {
                    use c6_sim::state::congress::{Issue, Resolution, Target, Vote};
                    let choices = view.congress_targets(issue);
                    let Some(&first) = choices.first() else {
                        continue;
                    };
                    let preferred = match issue {
                        Issue::MilitaryAdvisory => Target::Units(c6_rules::UnitClass::Melee),
                        Issue::Patronage => {
                            Target::GreatPeople(c6_rules::GreatPersonClass::Scientist)
                        }
                        Issue::DiplomaticVictory => Target::Player(view.actor()),
                        Issue::WorldReligion => {
                            let Some(id) = view
                                .player()
                                .religion
                                .or_else(|| view.founded_religions().next())
                            else {
                                continue;
                            };
                            Target::Religion(id)
                        }
                        _ => first,
                    };
                    let target = if choices.contains(&preferred) {
                        preferred
                    } else {
                        first
                    };
                    let mut vote = Vote {
                        choice: Resolution {
                            target,
                            support: !matches!(target, Target::Emergency(k) if !k.kind.aid() && k.target == view.actor()),
                        },
                        votes: 1,
                    };
                    if issue == Issue::DiplomaticVictory {
                        while vote.votes < 12
                            && (Vote {
                                votes: vote.votes + 1,
                                ..vote
                            })
                            .cost(view.game_speed())
                                <= view.player().diplomatic_favor
                        {
                            vote.votes += 1;
                        }
                    }
                    return Command::Vote(vote);
                }
                Obligation::ClaimGreatPerson(person) => {
                    return Command::GreatPerson(
                        c6_sim::progression::great_people::Order::Recruit(person),
                    );
                }
                Obligation::ChoosePantheon => {
                    if let Some(&belief) = view.available_pantheons().first() {
                        return Command::Religion(ReligionOrder::FoundPantheon { belief });
                    }
                }
                Obligation::ChooseReligion => {
                    if let Some(kind) = view.pending_religions().find(|k| !k.requires_custom_name())
                    {
                        return Command::Religion(ReligionOrder::DefineReligion {
                            kind,
                            custom_name: None,
                        });
                    }
                }
                Obligation::ChooseBelief => {
                    if let Some(belief) = view.pending_beliefs().next() {
                        return Command::Religion(ReligionOrder::AddBelief { belief });
                    }
                }
                Obligation::ChooseDedication => {
                    if let Some(dedication) = view.available_dedications().next() {
                        return Command::Progression(ProgressionOrder::ChooseDedication {
                            dedication,
                        });
                    }
                }
                Obligation::ResolveCapture(city) => {
                    return Command::City(CityOrder::ResolveCapture {
                        city,
                        disposition: c6_sim::CaptureDisposition::Keep,
                    });
                }
                Obligation::ChooseTech => {
                    if let Some(tech) = view.iter_available_techs().next() {
                        return Command::Progression(ProgressionOrder::ChooseTech { tech });
                    }
                }
                Obligation::ChooseCivic => {
                    if let Some(civic) = view.iter_available_civics().next() {
                        return Command::Progression(ProgressionOrder::ChooseCivic { civic });
                    }
                }
                Obligation::ConsiderGovernment => {
                    return Command::Progression(ProgressionOrder::ConsiderGovernment);
                }
                Obligation::ChoosePolicies => {
                    self.policies_set_turn = view.turn();
                    return Command::Progression(ProgressionOrder::SetPolicies {
                        policies: cards(view),
                    });
                }
                Obligation::ChooseProduction(city) => {
                    let options = view.iter_producible_items(city).collect::<Vec<_>>();
                    let city_count = view.player().cities.len();
                    let unit_count = view.player().units.len();
                    let pick = pick_production(&options, city_count, unit_count, rng);
                    if let Some(item) = pick {
                        return Command::City(CityOrder::Produce {
                            placement: c6_sim::state::QueuePlacement::Replace(0),
                            city,
                            item,
                        });
                    }
                }
            }
        }

        if !view.player().espionage.spies.is_empty()
            && let Some(order) = crate::espionage::choose(view)
        {
            return order;
        }

        // 2. Equip policies when unlocked and slots empty.
        if (view.player().policy_unlocked_this_turn || view.player().active_policies.is_empty())
            && self.policies_set_turn != view.turn()
        {
            let chosen = cards(view);
            self.policies_set_turn = view.turn();
            if !chosen.is_empty()
                && chosen != view.player().active_policies
                && view.player().last_policy_change != Some(view.turn())
            {
                return Command::Progression(ProgressionOrder::SetPolicies { policies: chosen });
            }
        }

        // 3. Claim a Pantheon as soon as Faith >= 25.
        if let Some(&belief) = view.available_pantheons().first() {
            return Command::Religion(ReligionOrder::FoundPantheon { belief });
        }

        // Fill a vacancy with a waiting governor before spending a title.
        if let Some((city, _)) = view
            .owned_cities()
            .find(|(city, _)| view.player().governor_at(*city).is_none())
        {
            if let Some(governor) = c6_rules::GovernorKind::ALL.into_iter().find(|&g| {
                view.player().governor_assignments[g as usize].is_none()
                    && view.can_assign_governor(g, city)
            }) {
                return Command::Progression(ProgressionOrder::AssignGovernor { governor, city });
            }
            if let Some(governor) = c6_rules::GovernorKind::ALL
                .into_iter()
                .find(|&g| view.player().can_appoint_governor(g))
            {
                return Command::Progression(ProgressionOrder::AppointGovernor { governor });
            }
        }

        // 3c. Send envoys to any met peaceable City-State.
        if view.player().envoys_available > 0 {
            for (pid, pkind, at_war) in view.iter_known_players() {
                if pkind == PlayerKind::CityState && !at_war && view.can_send_envoy(pid) {
                    return Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: pid });
                }
            }
        }

        // 4. Buy the starting melee unit when the treasury is rich.
        if view.player().gold >= 30_000 {
            if let Some((cid, _)) = view.owned_cities().next() {
                let warrior = view
                    .rules()
                    .leader(view.player().leader)
                    .map_or(UnitKind::Warrior, |l| l.unit(UnitKind::Warrior));
                let item = ProductionItem::Unit(warrior);
                if view.iter_city_construction(cid).any(|i| i == item)
                    && view
                        .purchase_cost(cid, item, c6_sim::economy::Currency::Gold)
                        .is_some_and(|c| view.player().gold >= c)
                {
                    return Command::City(CityOrder::Purchase {
                        currency: c6_sim::economy::Currency::Gold,
                        city: cid,
                        item,
                    });
                }
            }
        }

        // 5. Walled city ranged strikes.
        if let Some(strike) = crate::defensive_strike(view) {
            return strike;
        }

        // 6. Declare war on a met rival major civ once we have a small army.
        if view.player().units.len() >= 5 {
            for (pid, pkind, at_war) in view.iter_known_players() {
                if pkind == PlayerKind::Major && !at_war && view.can_declare_war(pid) {
                    return Command::Diplomacy(DiplomacyOrder::DeclareWar { target: pid });
                }
            }
        }

        // 7. Unit actions: Found city -> Improve tile -> Promote -> Attack -> Move/Explore.

        for (uid, u) in view.owned_units() {
            if self.acted_units.contains(&uid) || u.movement.is_zero() {
                continue;
            }
            let def = view.rules().unit(u.kind);

            if def.flags.can_create_park
                && let Some(north) = view.iter_park_sites(uid).next()
            {
                return Command::Culture(CultureOrder::CreatePark {
                    naturalist: uid,
                    north,
                });
            }
            if let Some(slot) = view.iter_creation_slots(uid).next() {
                return Command::GreatWork(c6_sim::progression::works::Order::Create {
                    creator: uid,
                    slot,
                });
            }

            // Settler: found immediately if valid, otherwise walk outward to find a site.
            if def.flags.can_found_city {
                if view.can_found_city(uid) {
                    let num = view.player().cities.len() + 1;
                    return Command::Unit(UnitOrder::FoundCity {
                        settler: uid,
                        name: format!("{} City {}", view.player().name, num),
                    });
                }
                self.acted_units.push(uid);
                if let Some(to) = view.iter_legal_step_moves(uid).max_by_key(|&m| {
                    view.owned_cities()
                        .map(|(_, c)| view.distance(m, c.plot))
                        .min()
                        .unwrap_or(0)
                }) {
                    return Command::Movement(MovementOrder::MoveUnit { unit: uid, to });
                }
                continue;
            }

            // Builder: build legal improvement on current plot if possible.
            if def.flags.can_improve {
                if let Some(&imp) = view.legal_improvements(uid).first() {
                    self.acted_units.push(uid);
                    return Command::Unit(UnitOrder::ImproveTile {
                        builder: uid,
                        improvement: imp,
                    });
                }
                let mut steps = [PlotId::NONE; 6];
                let moves = crate::legal_steps(view, uid, &mut steps);
                self.acted_units.push(uid);
                if !moves.is_empty() {
                    let to = moves[rng.below(moves.len() as u32) as usize];
                    return Command::Movement(MovementOrder::MoveUnit { unit: uid, to });
                }
                continue;
            }

            // Trader: establish a trade route if idle in an owned city.
            if def.flags.is_trader {
                if let Some(&dest) = view.legal_trade_destinations(uid).first() {
                    self.acted_units.push(uid);
                    return Command::Unit(UnitOrder::EstablishTradeRoute {
                        trader: uid,
                        destination: dest,
                    });
                }
                self.acted_units.push(uid);
                continue;
            }

            // Upgrade eligible units in friendly territory.
            if view.upgrade_quote(uid).is_some() {
                self.acted_units.push(uid);
                return Command::Unit(UnitOrder::UpgradeUnit { unit: uid });
            }

            // Pillage enemy improvements before moving/attacking.
            if view.can_pillage(uid) {
                self.acted_units.push(uid);
                return Command::Combat(CombatOrder::Pillage { unit: uid });
            }

            // Promote ready combat units.
            if let Some(promo) = view.iter_legal_promotions(uid).next() {
                self.acted_units.push(uid);
                return Command::Unit(UnitOrder::PromoteUnit {
                    unit: uid,
                    promotion: promo,
                });
            }

            // Attack best target if favorable or lethal.
            let attacks = view.iter_legal_attacks(uid);
            if let Some(best) = attacks.max_by_key(|a| {
                let lethal = if a.forecast.defender_damage >= 80 {
                    250
                } else {
                    0
                };
                lethal + a.forecast.defender_damage * 2 - a.forecast.attacker_damage
            }) {
                if best.forecast.defender_damage >= best.forecast.attacker_damage || u.hp > 60 {
                    self.acted_units.push(uid);
                    return Command::Combat(CombatOrder::Attack {
                        attacker: uid,
                        mode: best.mode,
                        plot: best.target_plot,
                    });
                }
            }

            // Heal if badly wounded.
            if u.hp < 40 && def.is_combat() {
                self.acted_units.push(uid);
                if !u.is_on_alert()
                    && view.can_fortify(uid)
                    && u.orders
                        != c6_sim::state::UnitOrders::active(c6_sim::state::UnitOperation::Fortify)
                {
                    return Command::Movement(MovementOrder::FortifyUnit { unit: uid });
                }
                continue;
            }

            // Move toward visible village, barbarian camp, war enemy, or unexplored frontier.
            let mut steps = [PlotId::NONE; 6];
            let moves = crate::legal_steps(view, uid, &mut steps);
            if moves.is_empty() {
                self.acted_units.push(uid);
                continue;
            }

            let target: Option<PlotId> = moves
                .iter()
                .copied()
                .find(|&m| view.is_visible_village(m) || view.is_visible_camp(m))
                .or_else(|| {
                    let goal = crate::nearest_enemy(view, u.plot)?;
                    moves
                        .iter()
                        .copied()
                        .min_by_key(|&m| view.distance(m, goal))
                })
                .or_else(|| {
                    // Prefer step adjacent to fogged tiles (exploration!).
                    moves.iter().copied().max_by_key(|&m| {
                        view.neighbors(m)
                            .into_iter()
                            .filter(|n| n.is_some() && !view.is_discovered(*n))
                            .count()
                    })
                });

            self.acted_units.push(uid);
            if let Some(to) = target {
                return Command::Movement(MovementOrder::MoveUnit { unit: uid, to });
            }
        }

        Command::EndTurn
    }
}

fn pick_production(
    options: &[ProductionItem],
    city_count: usize,
    unit_count: usize,
    rng: &mut Rng,
) -> Option<ProductionItem> {
    if options.is_empty() {
        return None;
    }
    let want = |item: ProductionItem| options.contains(&item).then_some(item);

    if city_count < 3
        && let Some(s) = want(ProductionItem::Unit(UnitKind::Settler))
    {
        return Some(s);
    }
    if unit_count < city_count * 3 + 2 {
        for uk in [
            UnitKind::Knight,
            UnitKind::Crossbowman,
            UnitKind::Swordsman,
            UnitKind::Horseman,
            UnitKind::Archer,
            UnitKind::Warrior,
            UnitKind::Slinger,
        ] {
            if let Some(item) = want(ProductionItem::Unit(uk)) {
                return Some(item);
            }
        }
    }
    for bk in [
        BuildingKind::Monument,
        BuildingKind::Granary,
        BuildingKind::Library,
        BuildingKind::AncientWalls,
        BuildingKind::Market,
        BuildingKind::Workshop,
    ] {
        if let Some(item) = want(ProductionItem::Building(bk)) {
            return Some(item);
        }
    }
    if let Some(dist) = options
        .iter()
        .copied()
        .find(|i| matches!(i, ProductionItem::District { .. }))
    {
        return Some(dist);
    }
    if let Some(b) = want(ProductionItem::Unit(UnitKind::Builder)) {
        return Some(b);
    }
    Some(options[rng.below(options.len() as u32) as usize])
}

fn cards(view: &PlayerView<'_>) -> Vec<c6_core::PolicyKind> {
    let mut slots = view.policy_slots();
    let mut cards = Vec::new();
    let available = view.available_policies();
    for &card in &available {
        let slot = view.rules().policy(card).slot as usize;
        if slot < 3 && slots[slot] > 0 {
            slots[slot] -= 1;
            cards.push(card);
        }
    }
    for card in available {
        if slots[3] == 0 {
            break;
        }
        if !cards.contains(&card) {
            cards.push(card);
            slots[3] -= 1;
        }
    }
    cards
}
