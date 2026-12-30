//! Trade and diplomatic choices available to the observing player.
use super::PlayerView;
use c6_core::PlayerId;
use c6_sim::{diplomacy, economy};

/// One nonzero standard effect in the other civilization's opinion of us.
/// Each agenda supplies its own reason visibility when attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OpinionModifier {
    pub reason: Option<c6_rules::modifier::opinion::Opinion>,
    pub value: i32,
}

impl<'a> PlayerView<'a> {
    /// Includes historical agenda scores. Private trade evaluations stay hidden.
    pub fn opinion_of_me(&self, other: PlayerId) -> Option<Vec<OpinionModifier>> {
        let access = self.diplomatic_visibility(other)?;
        let owner = self.world.state().players().get(other)?;
        if self.actor == other
            || self.player.kind != c6_sim::state::PlayerKind::Major
            || owner.kind != c6_sim::state::PlayerKind::Major
        {
            return None;
        }
        Some(
            c6_rules::modifier::opinion::DEFINITIONS
                .iter()
                .filter_map(|def| {
                    let value = self
                        .world
                        .state()
                        .diplomacy()
                        .opinion(other, self.actor, def.kind)
                        .value;
                    use c6_rules::modifier::opinion::Opinion::*;
                    let required = match def.kind {
                        Maat | LordOfMines | SixSkyNeighbor | SixSkyDistant | DistrictSpread
                        | DistrictsLeading | DistrictsLagging => 0,
                        kind => match kind.random_agenda() {
                            Some(a) if owner.civic_agenda == Some(a) => 3,
                            Some(_) => 2,
                            None => 1,
                        },
                    };
                    (value != 0).then_some(OpinionModifier {
                        value,
                        reason: (access >= required).then_some(def.kind),
                    })
                })
                .collect(),
        )
    }
    pub fn team_of(&self, id: PlayerId) -> Option<c6_core::TeamId> {
        if id == self.actor || self.has_met(id) {
            self.world.state().team_of(id)
        } else {
            None
        }
    }
    pub fn victory_options(&self) -> c6_sim::state::VictoryOptions {
        self.world.state().victory_options()
    }
    pub fn victory(&self) -> Option<c6_sim::state::Victory> {
        self.world.state().victory()
    }
    pub fn can_extend_game(&self) -> bool {
        self.world.state().can_extend_game(self.actor)
    }
    pub fn winning_team(&self) -> Option<c6_core::TeamId> {
        self.world.state().winning_team()
    }
    /// Resources assigned to this city at the last distribution, in grant
    /// order. Repeated entries each supply one amenity.
    pub fn city_resource_allocations(
        &self,
        city: c6_core::CityId,
    ) -> Option<impl Iterator<Item = c6_core::ResourceKind> + '_> {
        self.own_city(city)?;
        Some(
            self.player
                .luxury_allocations
                .iter()
                .filter_map(move |&(id, kind)| (id == city).then_some(kind)),
        )
    }

    pub fn luxury_supply(
        &self,
        resource: c6_core::ResourceKind,
    ) -> Option<economy::luxuries::Supply> {
        economy::luxuries::supply(self.rules(), self.world.state(), self.player, resource)
    }

    /// Negotiated peace starts with cession of every occupied city. Either
    /// side may propose returning specific cities instead.
    pub fn peace_terms(&self, other: PlayerId) -> Option<c6_sim::state::diplomacy::Terms> {
        diplomacy::conquest::peace_terms(self.world.state(), self.actor, other)
    }

    /// Current negotiations and enacted agreements. War cancels access
    /// immediately. Unswept payments are listed separately.
    pub fn iter_deals(&self) -> impl Iterator<Item = &'a c6_sim::state::diplomacy::Deal> + '_ {
        self.world.state().diplomacy().deals().iter().filter(|d| {
            d.partner(self.actor).is_some()
                && !(d.active && self.world.state().is_at_war(d.from, d.to))
        })
    }

    /// War-expired items still registered for the next treasury sweep.
    pub fn cancelled_deals(&self) -> impl Iterator<Item = &'a c6_sim::state::diplomacy::Deal> + '_ {
        self.world.state().diplomacy().deals().iter().filter(|d| {
            d.active
                && d.partner(self.actor).is_some()
                && self.world.state().is_at_war(d.from, d.to)
        })
    }

    /// Quote an offer, counteroffer or demand with the city's linked
    /// resources, works and ownership generation before committing.
    pub fn preview_deal(
        &self,
        order: diplomacy::deals::Order,
    ) -> Option<c6_sim::state::diplomacy::Deal> {
        diplomacy::deals::proposal(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
            order,
        )
    }

    /// Checks a complete order, including locked city items and the current
    /// stockpile room for each side of an incoming proposal.
    pub fn can_order_deal(&self, order: diplomacy::deals::Order) -> bool {
        diplomacy::deals::can_order(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
            order,
        )
    }

    /// Whether this direction of access can be added to an exchange.
    pub fn can_trade_borders(&self, from: PlayerId, to: PlayerId) -> bool {
        [from, to].contains(&self.actor)
            && diplomacy::deals::can_trade_borders(self.stock_ids, self.world.state(), from, to)
    }

    pub fn can_offer_friendship(&self, other: PlayerId) -> bool {
        diplomacy::deals::can_offer_treaty(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
            other,
            None,
        )
    }

    /// The pair's live XP2 point meter and expiration clock.
    pub fn alliance_progress(
        &self,
        other: PlayerId,
    ) -> Option<diplomacy::alliances::AllianceProgress> {
        self.relation(other)?.alliance_kind?;
        diplomacy::alliances::progress(self.rules(), self.world.state(), self.actor, other)
    }

    /// Includes same-type renewal at five through zero turns remaining.
    pub fn can_offer_alliance(&self, other: PlayerId, kind: c6_rules::Alliance) -> bool {
        diplomacy::deals::can_offer_treaty(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
            other,
            Some(kind),
        )
    }

    /// Directional facts known to both participants. The partner's other
    /// incidents and casus belli history stay private.
    pub fn denounced_me_on(&self, other: PlayerId) -> Option<u32> {
        self.relation(other)?;
        self.world
            .state()
            .diplomacy()
            .get(other, self.actor)
            .history
            .denounced_on
    }

    /// XP2's signed pair balance. Positive when the observer holds
    /// grievances, negative when the partner holds them.
    pub fn grievances_against(&self, other: PlayerId) -> Option<i32> {
        let caused = self.relation(other)?.grievances;
        Some(
            self.world
                .state()
                .diplomacy()
                .get(other, self.actor)
                .grievances
                - caused,
        )
    }

    /// Bilateral incidents in occurrence order. Grievance descriptions
    /// contain no coordinates, hidden promise details or third-party balances.
    pub fn grievance_log(
        &self,
        other: PlayerId,
    ) -> Option<impl DoubleEndedIterator<Item = &c6_sim::state::diplomacy::GrievanceEntry>> {
        self.relation(other)?;
        Some(
            self.world
                .state()
                .diplomacy()
                .grievance_log(self.actor, other),
        )
    }

    pub fn tension(&self, other: PlayerId) -> Option<c6_sim::state::diplomacy::Tension> {
        self.relation(other)?;
        Some(self.world.state().diplomacy().tension(self.actor, other))
    }

    pub fn war_cause(&self, other: PlayerId) -> Option<c6_sim::state::diplomacy::WarCause> {
        self.relation(other)?;
        self.world.state().diplomacy().war_cause(self.actor, other)
    }

    pub fn can_demand(&self, target: PlayerId) -> bool {
        diplomacy::deals::can_demand(self.world.state(), self.actor, target)
    }
    /// Current empire rates, including active deals, before any further orders.
    pub fn gold_budget(&self) -> economy::treasury::GoldBudget {
        economy::treasury::gold_budget(self.rules(), self.stock_ids, self.world.state(), self.actor)
    }
    pub fn tradable_gold_per_turn(&self) -> u32 {
        economy::treasury::tradable_income(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
        )
    }
    pub fn friendly_meeting_opinion_of_me(&self, other: PlayerId) -> Option<u8> {
        self.has_met(other).then(|| {
            self.world
                .state()
                .diplomacy()
                .opinion(
                    other,
                    self.actor,
                    c6_rules::modifier::opinion::Opinion::FriendlyMeeting,
                )
                .value as u8
        })
    }

    /// The participant's opinion of the observer after receiving tribute demands.
    pub fn demand_opinion_of_me(
        &self,
        other: PlayerId,
    ) -> Option<c6_sim::state::diplomacy::DemandOpinion> {
        self.has_met(other).then(|| {
            self.world
                .state()
                .diplomacy()
                .get(other, self.actor)
                .history
                .demands
        })
    }

    pub fn available_mission(
        &self,
        host: PlayerId,
    ) -> Option<c6_sim::state::diplomacy::DiplomaticMission> {
        diplomacy::missions::available(self.stock_ids, self.world.state(), self.actor, host)
    }

    fn can_reply(&self) -> bool {
        self.world.state().phase() != c6_sim::state::Phase::Finished
            && self.world.state().pending_capture().is_none()
            && self.world.state().congress().agenda.is_empty()
    }

    /// Only the human can see the current selections. No hidden city
    /// coordinates are published, even when a visit is on offer.
    pub fn first_meeting_choices(&self) -> impl Iterator<Item = c6_sim::DiplomacyOrder> + '_ {
        diplomacy::meetings::pending(self.world.state(), self.actor)
            .filter(|_| self.can_reply())
            .into_iter()
            .flat_map(|(sender, stage)| {
                [true, false]
                    .into_iter()
                    .filter(move |&positive| {
                        !positive
                            || stage
                                != c6_sim::state::diplomacy::FirstMeetingStage::HospitalityThanks
                    })
                    .map(move |positive| c6_sim::DiplomacyOrder::AnswerFirstMeeting {
                        sender,
                        stage,
                        positive,
                    })
            })
    }

    pub fn incoming_mission(
        &self,
        sender: PlayerId,
    ) -> Option<c6_sim::state::diplomacy::DiplomaticMission> {
        diplomacy::missions::pending(self.world.state(), self.actor, sender)
    }

    /// Includes direct peace with city-states, which cannot negotiate deals.
    pub fn can_make_peace(&self, target: PlayerId) -> bool {
        diplomacy::can_make_peace(self.world.state(), self.actor, target).is_ok()
    }

    pub fn can_declare_war(&self, target: PlayerId) -> bool {
        self.can_declare_war_with_cause(target, c6_sim::state::diplomacy::WarCause::Surprise)
            || self.can_declare_war_with_cause(target, c6_sim::state::diplomacy::WarCause::Formal)
    }
    pub fn can_declare_war_with_cause(
        &self,
        target: PlayerId,
        cause: c6_sim::state::diplomacy::WarCause,
    ) -> bool {
        diplomacy::can_declare_war_with_cause(
            self.rules(),
            self.stock_ids,
            self.world.state(),
            self.actor,
            target,
            cause,
        )
    }
    pub fn war_choices(
        &self,
        target: PlayerId,
    ) -> impl Iterator<Item = c6_sim::state::diplomacy::WarCause> + '_ {
        c6_sim::state::diplomacy::WarCause::DECLARATIONS
            .into_iter()
            .filter(move |&cause| self.can_declare_war_with_cause(target, cause))
    }
    pub fn can_denounce(&self, target: PlayerId) -> bool {
        diplomacy::statements::can_denounce(self.world.state(), self.actor, target)
    }
    /// The observer's own record of incidents and answers from this partner.
    pub fn promise_status(
        &self,
        other: PlayerId,
        kind: c6_sim::state::diplomacy::PromiseKind,
    ) -> Option<c6_sim::state::diplomacy::PromiseStatus> {
        self.relation(other)?;
        let mut status = self
            .world
            .state()
            .diplomacy()
            .promise(self.actor, other, kind);
        if kind == c6_sim::state::diplomacy::PromiseKind::Troops
            && let Some(p) = &mut status.promise
        {
            p.broken = p.reported;
        }
        Some(status)
    }
    /// Answers already given by the observer. Incursions recorded by the
    /// other party remain private.
    pub fn promise_made_to(
        &self,
        other: PlayerId,
        kind: c6_sim::state::diplomacy::PromiseKind,
    ) -> Option<c6_sim::state::diplomacy::Promise> {
        self.relation(other)?;
        let mut p = self
            .world
            .state()
            .diplomacy()
            .promise(other, self.actor, kind)
            .promise?;
        if kind == c6_sim::state::diplomacy::PromiseKind::Troops {
            p.broken = p.reported;
        }
        Some(p)
    }

    /// For troop warnings, accepting gives the pledge, declining ignores
    /// the warning, and the separate hostile response declares surprise war.
    pub fn border_warning_choices(
        &self,
        requester: PlayerId,
    ) -> impl Iterator<Item = c6_sim::DiplomacyOrder> {
        use c6_sim::DiplomacyOrder::{AnswerPromise, DeclareWarWithCause};
        use c6_sim::state::diplomacy::{PromiseKind::Troops, WarCause::Surprise};
        let pending = self.can_answer_promise(requester, Troops);
        let answer = |accept| AnswerPromise {
            requester,
            kind: Troops,
            accept,
        };
        let war = pending
            && self.player.human_difficulty.is_some()
            && self.can_declare_war_with_cause(requester, Surprise);
        [
            pending.then(|| answer(true)),
            war.then_some(DeclareWarWithCause {
                target: requester,
                cause: Surprise,
            }),
            pending.then(|| answer(false)),
        ]
        .into_iter()
        .flatten()
    }

    pub fn can_request_promise(
        &self,
        target: PlayerId,
        kind: c6_sim::state::diplomacy::PromiseKind,
    ) -> bool {
        diplomacy::statements::can_request_kind(self.world.state(), self.actor, target, kind)
    }
    pub fn can_answer_promise(
        &self,
        requester: PlayerId,
        kind: c6_sim::state::diplomacy::PromiseKind,
    ) -> bool {
        self.can_reply()
            && diplomacy::statements::can_answer_kind(
                self.world.state(),
                self.actor,
                requester,
                kind,
            )
    }
    pub fn can_request_conversion_promise(&self, target: PlayerId) -> bool {
        diplomacy::statements::can_request(self.world.state(), self.actor, target)
    }
    pub fn can_answer_conversion_promise(&self, requester: PlayerId) -> bool {
        self.can_reply()
            && diplomacy::statements::can_answer(self.world.state(), self.actor, requester)
    }
}

/// Individual items listed at the negotiating table. An exchange still
/// needs compatible receiving slots after accounting for the other items.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DealAssets {
    /// Independent whole-unit limits before any other item is enacted.
    pub gold: u32,
    pub gold_per_turn: u16,
    pub favor: u16,
    pub open_borders: bool,
    /// Maximum amounts for direct shipments before adding cities.
    pub resources: Vec<(c6_core::ResourceKind, u16)>,
    pub cities: Vec<c6_core::CityId>,
    pub works: Vec<c6_sim::state::works::WorkIdentity>,
    pub captives: Vec<u16>,
}

impl PlayerView<'_> {
    /// Items the observer can request when initiating tribute.
    pub fn demand_assets(&self, target: PlayerId) -> Option<DealAssets> {
        if !self.can_demand(target) {
            return None;
        }
        Some(DealAssets {
            gold: 0,
            favor: 0,
            open_borders: false,
            ..self.deal_assets(target, self.actor)?
        })
    }

    /// The observer must be one of the two parties. Only the receiving
    /// player's own captured agents are eligible for release.
    pub fn deal_assets(&self, from: PlayerId, to: PlayerId) -> Option<DealAssets> {
        let payer = self.world.state().players().get(from)?;
        let recipient = self.world.state().players().get(to)?;
        if from == to
            || ![from, to].contains(&self.actor)
            || [payer, recipient]
                .iter()
                .any(|p| !p.alive || p.kind != c6_sim::state::PlayerKind::Major)
            || !self.world.state().diplomacy().has_met(from, to)
        {
            return None;
        }
        let peace = self.world.state().is_at_war(from, to);
        let cities = payer
            .cities_in_slot_order()
            .filter(|&id| diplomacy::assets::tradable_city(self.world.state(), id, from, to, peace))
            .collect();
        let works = diplomacy::assets::tradable_works(self.rules(), self.world.state(), from)
            .filter_map(|w| w.identity())
            .collect();
        let captives = recipient.captives_held_by(from).collect();
        Some(DealAssets {
            gold: diplomacy::deals::tradable_gold(payer),
            gold_per_turn: economy::treasury::tradable_income(
                self.rules(),
                self.stock_ids,
                self.world.state(),
                from,
            )
            .min(u32::from(u16::MAX)) as u16,
            favor: diplomacy::deals::tradable_favor(payer),
            open_borders: self.can_trade_borders(from, to),
            resources: diplomacy::deals::tradable_resources(
                self.rules(),
                self.world.state(),
                payer,
                recipient,
            ),
            cities,
            works,
            captives,
        })
    }
}

impl PlayerView<'_> {
    /// Joint wars require both parties to be at peace with the target.
    /// For third-party wars, `from` joins `to` in an existing conflict.
    pub fn war_agreement_choices(
        &self,
        from: PlayerId,
        to: PlayerId,
        target: PlayerId,
        kind: diplomacy::agreements::Kind,
    ) -> impl Iterator<Item = c6_sim::state::diplomacy::WarAgreement> + '_ {
        use c6_sim::state::diplomacy::{WarAgreement, WarCause};
        WarCause::DECLARATIONS
            .into_iter()
            .chain([WarCause::DefensivePact, WarCause::Emergency])
            .map(move |cause| WarAgreement { target, cause })
            .filter(move |&agreement| {
                [from, to].contains(&self.actor)
                    && diplomacy::agreements::available(
                        self.rules(),
                        self.stock_ids,
                        self.world.state(),
                        from,
                        to,
                        kind,
                        agreement,
                    )
            })
    }

    pub fn joint_war_target(&self, other: PlayerId) -> Option<PlayerId> {
        self.world
            .state()
            .diplomacy()
            .joint_war_target(self.actor, other)
    }
}
