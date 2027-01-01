//! Flat N x N diplomacy matrix with O(1) bitmask fast-paths for war/contact checks.

mod grievances;
pub use grievances::{GrievanceEntry, GrievanceReason, Tension};
pub(in crate::state) mod opinion;
use c6_core::{BitMask64, PlayerId};
use c6_rules::modifier::opinion::Opinion;
pub use opinion::{OpinionScore, PairRequirements};
use serde::{Deserialize, Serialize};

/// The initiating direction records the cause. An inherited city-state war
/// remembers its sponsor so that losing suzerainty can dissolve the right pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WarCause {
    Formal,
    Surprise,
    DefensivePact,
    Emergency,
    Suzerain(PlayerId),
    Holy,
    Liberation,
    Reconquest,
    Protectorate,
    Colonial,
    Territorial,
    GoldenAge,
    Ideological,
    Retribution,
}

impl WarCause {
    /// Declarations available to the initiating player, excluding automatic joins.
    pub const DECLARATIONS: [Self; 11] = [
        Self::Surprise,
        Self::Formal,
        Self::Holy,
        Self::Liberation,
        Self::Reconquest,
        Self::Protectorate,
        Self::Colonial,
        Self::Territorial,
        Self::GoldenAge,
        Self::Ideological,
        Self::Retribution,
    ];

    pub const fn warmonger_percent(self) -> i32 {
        match self {
            Self::Formal => 100,
            Self::Surprise => 150,
            Self::Territorial => 75,
            Self::Colonial | Self::Holy | Self::Ideological | Self::Retribution => 50,
            Self::GoldenAge => 25,
            Self::Emergency
            | Self::DefensivePact
            | Self::Suzerain(_)
            | Self::Liberation
            | Self::Reconquest
            | Self::Protectorate => 0,
        }
    }
}

/// The opinion of the player who ceded tribute toward the demanding player.
/// XP2 accumulates this separately from grievances and resets the recovery clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DemandOpinion {
    pub value: i32,
    pub turns_since_change: u8,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomaticHistory {
    /// This player received hospitality or exchanged capital locations.
    pub had_friendly_meeting: bool,
    #[serde(default)]
    pub demands: DemandOpinion,
    pub tiles_culture_bombed: u32,
    pub cities_razed: u32,
    pub cities_liberated: u32,
    pub denounced_on: Option<u32>,
    /// Last attributed incursion, kept for Holy War even after the warning window closes.
    pub converted_on: Option<u32>,
    pub broken_promise_on: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromiseKind {
    Conversion,
    Settlement,
    Excavation,
    Espionage,
    /// Automatic border warning. The recipient can pledge or ignore it.
    Troops,
}
impl PromiseKind {
    pub const ALL: [Self; 5] = [
        Self::Conversion,
        Self::Settlement,
        Self::Excavation,
        Self::Espionage,
        Self::Troops,
    ];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromiseStatus {
    pub incursion: Option<u32>,
    pub requested: bool,
    pub promise: Option<Promise>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Promise {
    pub turn: u32,
    pub accepted: bool,
    pub broken: bool,
    pub reported: bool,
    pub repeat_pending: bool,
    /// Retain the last answer to exclude older incursions from later requests.
    pub expired: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomaticMission {
    Delegation,
    Embassy,
}

impl DiplomaticMission {
    /// Scale the gold cost, then round down to a multiple of five.
    pub fn cost(self, speed: c6_rules::GameSpeed) -> i64 {
        let cost = speed.adjust(match self {
            Self::Delegation => 25,
            Self::Embassy => 50,
        });
        i64::from(cost / 5) * 500
    }
}

/// A representation is directed from the sending player to the host.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Representation {
    #[default]
    None,
    Proposed(DiplomaticMission),
    Present(DiplomaticMission),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Relation {
    #[serde(default)]
    pub representation: Representation,
    #[serde(default)]
    pub history: DiplomaticHistory,
    pub met: bool,
    /// First contact, valid only when met. Both directions share the date.
    pub met_turn: u32,
    pub at_war: bool,
    pub open_borders: bool,
    pub friendship: bool,
    pub alliance: bool,
    /// Expiry rechecks visibility only for the first player in seat order.
    pub(crate) expired_alliance_visibility: bool,
    #[serde(default)]
    pub alliance_kind: Option<c6_rules::Alliance>,
    /// Quarter points earned with this partner. XP2 keeps the balance between treaties.
    #[serde(default)]
    pub alliance_points: i32,
    /// XP2 keeps the conquest claim after a peace ends active occupation.
    pub occupies_original_city: bool,
    /// Attacking a city-state blocks envoys independently of subsequent war causes.
    pub influence_blocked: bool,
    /// PlayerIsAtPeace failed before the city-state owner was defeated.
    /// Stored on (subject, owner) independently of the diplomatic truce.
    pub(in crate::state) failed_peace_on_defeat: bool,
    pub grievances: i32,
    // An incident can cancel the balance without clearing its direction.
    pub(crate) cancelled_against: bool,
    // Occupation can grow the pair's balance without a holder. It has
    // no diplomatic effect until an incident establishes one.
    pub(crate) unclaimed_grievances: i32,
    #[serde(default)]
    pub weariness: i32,
    /// Detonations by the other player while this seat was already at war with them.
    pub wartime_detonations: u32,
    pub peace_until: u32,
    /// Directional combat history. Peace leaves the score to decay on
    /// this player's activations. A new declaration clears both sides.
    pub war_score_q8: i32,
    pub war_initialized: bool,
    pub war_changed_turn: u32,
    #[serde(default)]
    pub initiated_war: Option<WarCause>,
    /// Outgoing visibility suspensions from this seat to the other.
    /// Repeated declarations stack even when the war is already active.
    pub sight_blockers: u32,
    /// Envoys sent by `a` to city-state `b` (stored asymmetrically on `(a, b)`).
    pub envoys_sent: u16,
    pub max_envoys_sent: u16,
    pub shared_emergency: bool,
    pub permanent_alliance: bool,
}

/// Human-facing selections. Only exit is available on the final thanks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FirstMeetingStage {
    NearInitiator,
    HospitalityThanks,
    NearRecipient,
    VisitRecipient,
    NeutralGround,
    ExchangeCapitals,
}

/// Hospitality is a saved location, never exposed by PlayerView::relation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstMeeting {
    pub human: PlayerId,
    pub computer: PlayerId,
    pub stage: FirstMeetingStage,
    pub hospitality: Option<c6_core::PlotId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomacyMatrix {
    /// One 64-slot row per initialized participant, in configuration order.
    pub(in crate::state) first_impressions: Vec<u8>,
    pub(in crate::state) grievance_log: Vec<GrievanceEntry>,
    pub(in crate::state) requirements: Vec<(PlayerId, PlayerId, PairRequirements)>,
    /// Sampled and lingering opinions by observer.
    pub(in crate::state) opinions: Vec<Vec<opinion::Entry>>,
    pub(in crate::state) incursions: Vec<opinion::Incursion>,
    pub(in crate::state) introductions: Vec<FirstMeeting>,
    /// Indexed by observer, then stable city slot.
    pub(in crate::state) city_reports: Vec<Vec<Option<CityReport>>>,
    /// Keep warning history sparse, separate from the hot relation matrix.
    #[serde(default)]
    warnings: Vec<(PlayerId, PlayerId, PromiseKind, PromiseStatus)>,
    #[serde(default)]
    pub(in crate::state) levies: Vec<Levy>,
    #[serde(default)]
    pub(in crate::state) deals: Vec<Deal>,
    stride: usize,
    cells: Vec<Relation>,
    war_masks: Vec<BitMask64>,
    // A war and its settlement can both occur between two commands.
    // Preserve the start even when the final relation is unchanged.
    war_starts: Vec<u32>,
    met_masks: Vec<BitMask64>,
    open_borders_masks: Vec<BitMask64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Levy {
    /// Resetting a provider's counter does not clear another player's unit flags.
    pub counter_active: bool,
    pub city_state: PlayerId,
    pub commander: PlayerId,
    pub expires: u32,
    pub units: Vec<c6_core::UnitId>,
}

/// Private observation for the district combat signal. Only the resulting
/// tally is exposed to the observer. Ownership changes invalidate the ID.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct CityReport {
    pub base: i32,
    pub wonders: BitMask64,
}

impl Relation {
    pub fn sight(self, speed: c6_rules::GameSpeed) -> crate::state::reports::AllianceSight {
        use crate::state::reports::AllianceSight;
        if self.permanent_alliance
            || self.shared_emergency
            || self.alliance_kind == Some(c6_rules::Alliance::Military)
                && self.alliance_level(speed) >= 2
        {
            AllianceSight::Shared
        } else if self.alliance {
            AllianceSight::Trait
        } else {
            AllianceSight::None
        }
    }

    /// XP2 stores the level thresholds in quarter points, just like the balance.
    pub fn alliance_level(self, speed: c6_rules::GameSpeed) -> u8 {
        if !self.alliance {
            return 0;
        }
        self.alliance_progress(speed).0
    }

    /// Diplomatic cache values in quarter points. Level three displays
    /// cumulative points with no further target. An expired treaty keeps
    /// its earned progress for a future declaration of any type.
    pub fn alliance_progress(self, speed: c6_rules::GameSpeed) -> (u8, i32, i32) {
        let points = self.alliance_points;
        let second = speed.adjust(320);
        let third = speed.adjust(960);
        if points < second {
            (1, points, second)
        } else if points < third {
            (2, points - second, third - second)
        } else {
            (3, points, 0)
        }
    }
}

impl DiplomacyMatrix {
    pub(crate) fn knows_war_city(&self, actor: PlayerId, city: c6_core::CityId) -> bool {
        self.city_reports[actor.index()]
            .get(city.index())
            .is_some_and(Option::is_some)
    }

    pub(in crate::state) fn forget_war_city(&mut self, city: c6_core::CityId) {
        for row in &mut self.city_reports {
            if let Some(slot) = row.get_mut(city.index()) {
                *slot = None;
            }
        }
    }

    pub fn first_meetings(&self) -> &[FirstMeeting] {
        &self.introductions
    }

    pub fn promise(
        &self,
        requester: PlayerId,
        target: PlayerId,
        kind: PromiseKind,
    ) -> PromiseStatus {
        self.warnings
            .iter()
            .find(|&&(a, b, k, _)| (a, b, k) == (requester, target, kind))
            .map(|row| row.3)
            .unwrap_or_default()
    }

    pub(in crate::state) fn set_promise(
        &mut self,
        requester: PlayerId,
        target: PlayerId,
        kind: PromiseKind,
        status: PromiseStatus,
    ) {
        if let Some(i) = self
            .warnings
            .iter()
            .position(|&(a, b, k, _)| (a, b, k) == (requester, target, kind))
        {
            if status == PromiseStatus::default() {
                self.warnings.remove(i);
            } else {
                self.warnings[i].3 = status;
            }
        } else if status != PromiseStatus::default() {
            self.warnings.push((requester, target, kind, status));
        }
    }
    pub fn warnings(&self) -> &[(PlayerId, PlayerId, PromiseKind, PromiseStatus)] {
        &self.warnings
    }

    pub(in crate::state) fn set_representation(
        &mut self,
        sender: PlayerId,
        host: PlayerId,
        value: Representation,
    ) {
        let i = self.idx(sender, host);
        self.cells[i].expired_alliance_visibility = false;
        self.cells[i].representation = value;
    }

    pub(in crate::state) fn set_occupation_claim(
        &mut self,
        owner: PlayerId,
        prior: PlayerId,
        value: bool,
    ) {
        let i = self.idx(owner, prior);
        self.cells[i].occupies_original_city = value;
    }

    pub(in crate::state) fn set_influence_blocked(
        &mut self,
        sender: PlayerId,
        minor: PlayerId,
        blocked: bool,
    ) {
        let i = self.idx(sender, minor);
        self.cells[i].influence_blocked = blocked;
    }

    /// Only these pairs can change during statement settlement. Merge the
    /// sparse pledges and the history row in player slot order.
    pub(crate) fn statement_targets(&self, owner: PlayerId) -> BitMask64 {
        let mut targets = BitMask64::EMPTY;
        for (from, to, req) in &self.requirements {
            if *from == owner && req.ignored_pledges != 0 {
                targets.insert(to.index());
            }
        }
        let start = owner.index() * self.stride;
        for (i, relation) in self.cells[start..start + self.stride].iter().enumerate() {
            let history = &relation.history;
            if history.demands.value != 0 || history.denounced_on.is_some() {
                targets.insert(i);
            }
        }
        targets
    }

    pub(in crate::state) fn set_history(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        history: DiplomaticHistory,
    ) {
        let i = self.idx(a, b);
        self.cells[i].history = history;
    }

    pub(in crate::state) fn permanent_alliance(&mut self, a: PlayerId, b: PlayerId, turn: u32) {
        self.set_met(a, b, turn);
        for idx in [self.idx(a, b), self.idx(b, a)] {
            self.cells[idx].permanent_alliance = true;
            self.cells[idx].friendship = true;
        }
        self.treaties(a, b);
    }
    pub(in crate::state) fn emergency_access(&mut self, a: PlayerId, b: PlayerId, open: bool) {
        for i in [self.idx(a, b), self.idx(b, a)] {
            self.cells[i].shared_emergency = open;
        }
    }
    pub(in crate::state) fn set_alliance_points(&mut self, a: PlayerId, b: PlayerId, points: i32) {
        for idx in [self.idx(a, b), self.idx(b, a)] {
            self.cells[idx].alliance_points = points;
        }
    }

    pub fn levies(&self) -> &[Levy] {
        &self.levies
    }

    pub fn is_levied(&self, unit: c6_core::UnitId) -> bool {
        self.levies.iter().any(|levy| levy.units.contains(&unit))
    }

    pub fn deals(&self) -> &[Deal] {
        &self.deals
    }

    pub fn allies(
        &self,
        player: PlayerId,
    ) -> impl Iterator<Item = (PlayerId, c6_rules::Alliance)> + '_ {
        self.deals
            .iter()
            .filter(|d| d.active)
            .filter_map(move |d| Some((d.partner(player)?, d.terms.alliance?)))
    }

    pub(in crate::state) fn recheck_visibility(&mut self, a: PlayerId, b: PlayerId) {
        let i = self.idx(a, b);
        self.cells[i].expired_alliance_visibility = false;
    }

    pub(in crate::state) fn research_visibility(&mut self, a: PlayerId) {
        let start = a.index() * self.stride;
        for relation in &mut self.cells[start..start + self.stride] {
            relation.expired_alliance_visibility = false;
        }
    }

    pub(in crate::state) fn refresh_agreements(&mut self, a: PlayerId, b: PlayerId) {
        let mut alliance = None;
        let mut friendship = self.get(a, b).permanent_alliance;
        let mut ab = false;
        let mut ba = false;
        for deal in self
            .deals
            .iter()
            .filter(|d| d.active && d.between(a, b) && !self.at_war(a, b))
        {
            let t = &deal.terms;
            alliance = alliance.or(t.alliance);
            friendship |= t.friendship;
            let (first, second) = if deal.from == a {
                (&t.give, &t.request)
            } else {
                (&t.request, &t.give)
            };
            ab |= first.open_borders;
            ba |= second.open_borders;
        }
        if alliance.is_none() && self.get(a, b).alliance {
            let later = self.idx(a.max(b), a.min(b));
            self.cells[later].expired_alliance_visibility = true;
        }
        for idx in [self.idx(a, b), self.idx(b, a)] {
            self.cells[idx].alliance_kind = alliance;
            self.cells[idx].alliance = alliance.is_some();
            self.cells[idx].friendship = friendship || alliance.is_some();
        }
        self.set_open_borders(a, b, ab || alliance.is_some());
        self.set_open_borders(b, a, ba || alliance.is_some());
        self.treaties(a, b);
    }

    pub fn new(player_count: usize) -> Self {
        assert!(
            player_count <= 64,
            "bitmask fast-path supports up to 64 players"
        );
        Self {
            first_impressions: Vec::new(),
            requirements: Vec::new(),
            grievance_log: Vec::new(),
            opinions: vec![Vec::new(); player_count],
            incursions: Vec::new(),
            deals: Vec::new(),
            city_reports: vec![Vec::new(); player_count],
            warnings: Vec::new(),
            introductions: Vec::new(),
            levies: Vec::new(),
            stride: player_count,
            cells: vec![Relation::default(); player_count * player_count],
            war_masks: vec![BitMask64::EMPTY; player_count],
            war_starts: vec![0; player_count],
            met_masks: vec![BitMask64::EMPTY; player_count],
            open_borders_masks: vec![BitMask64::EMPTY; player_count],
        }
    }

    pub fn ensure_player(&mut self, id: PlayerId) {
        let needed = id.index() + 1;
        if needed <= self.stride {
            return;
        }
        assert!(needed <= 64, "bitmask fast-path supports up to 64 players");
        let old_stride = self.stride;
        let mut next = vec![Relation::default(); needed * needed];
        for r in 0..old_stride {
            for c in 0..old_stride {
                next[r * needed + c] = self.cells[r * old_stride + c];
            }
        }
        self.cells = next;
        self.stride = needed;
        self.city_reports.resize_with(needed, Vec::new);
        self.opinions.resize_with(needed, Vec::new);
        self.war_masks.resize(needed, BitMask64::EMPTY);
        self.war_starts.resize(needed, 0);
        self.met_masks.resize(needed, BitMask64::EMPTY);
        self.open_borders_masks.resize(needed, BitMask64::EMPTY);
    }

    #[inline]
    fn idx(&self, a: PlayerId, b: PlayerId) -> usize {
        a.index() * self.stride + b.index()
    }

    #[inline]
    pub fn get(&self, a: PlayerId, b: PlayerId) -> Relation {
        let ai = a.index();
        let bi = b.index();
        if ai >= self.stride || bi >= self.stride {
            return Relation::default();
        }
        self.cells[ai * self.stride + bi]
    }

    /// 1-cycle O(1) war check via pre-maintained bitmask.
    #[inline]
    pub fn at_war(&self, a: PlayerId, b: PlayerId) -> bool {
        let ai = a.index();
        ai < self.stride && self.war_masks[ai].contains(b.index())
    }

    #[inline]
    pub fn has_met(&self, a: PlayerId, b: PlayerId) -> bool {
        let ai = a.index();
        ai < self.stride && self.met_masks[ai].contains(b.index())
    }

    /// True if `visitor` has open borders inside `host`'s territory.
    #[inline]
    pub fn has_open_borders(&self, host: PlayerId, visitor: PlayerId) -> bool {
        let hi = host.index();
        hi < self.stride
            && (self.open_borders_masks[hi].contains(visitor.index())
                || self.get(host, visitor).shared_emergency
                || self.get(host, visitor).permanent_alliance)
    }

    #[inline]
    pub fn war_starts(&self, a: PlayerId) -> u32 {
        self.war_starts.get(a.index()).copied().unwrap_or_default()
    }

    #[inline]
    pub fn war_mask(&self, a: PlayerId) -> BitMask64 {
        self.war_masks
            .get(a.index())
            .copied()
            .unwrap_or(BitMask64::EMPTY)
    }

    #[inline]
    pub fn met_mask(&self, a: PlayerId) -> BitMask64 {
        self.met_masks
            .get(a.index())
            .copied()
            .unwrap_or(BitMask64::EMPTY)
    }

    pub(in crate::state) fn set_met(&mut self, a: PlayerId, b: PlayerId, turn: u32) {
        if a == b || self.has_met(a, b) {
            return;
        }
        self.ensure_player(a);
        self.ensure_player(b);
        let ab = self.idx(a, b);
        let ba = self.idx(b, a);
        self.cells[ab].met = true;
        self.cells[ba].met = true;
        self.cells[ab].met_turn = turn;
        self.cells[ba].met_turn = turn;
        self.met_masks[a.index()].insert(b.index());
        self.met_masks[b.index()].insert(a.index());
    }

    pub fn joint_war_target(&self, a: PlayerId, b: PlayerId) -> Option<PlayerId> {
        self.deals
            .iter()
            .filter(|d| d.active && d.between(a, b))
            .find_map(|d| d.terms.joint_war.map(|war| war.target))
    }

    pub fn war_cause(&self, a: PlayerId, b: PlayerId) -> Option<WarCause> {
        self.get(a, b)
            .initiated_war
            .or_else(|| self.get(b, a).initiated_war)
    }

    pub(in crate::state) fn change_war_score(&mut self, a: PlayerId, b: PlayerId, delta: i32) {
        let index = self.idx(a, b);
        self.cells[index].war_score_q8 += delta;
    }

    /// Shared by envoy tiers and the PLAYER_IS_SUZERAIN requirement set.
    pub fn city_state_peace(&self, subject: PlayerId, minor: PlayerId) -> bool {
        let pair = self.get(subject, minor);
        pair.met && !pair.at_war && !pair.failed_peace_on_defeat
    }

    /// AllPlayers drops the defeated subject, so a revived major gets a
    /// fresh test. A defeated owner keeps tracking the surviving subjects.
    /// SetAtWar(NO_WAR) dispatches no peace signal for those requirements.
    pub(in crate::state) fn reset_war_on_defeat(
        &mut self,
        other: PlayerId,
        defeated: PlayerId,
        turn: u32,
        turns: u32,
        minor: bool,
    ) {
        let old = self.get(other, defeated);
        self.set_war(other, defeated, None, turn, turns);
        if minor && (old.at_war || old.failed_peace_on_defeat) {
            let index = self.idx(other, defeated);
            self.cells[index].failed_peace_on_defeat = true;
        }
    }

    pub(in crate::state) fn change_sight_blockers(
        &mut self,
        donor: PlayerId,
        viewer: PlayerId,
        count: u32,
        add: bool,
    ) -> bool {
        let index = self.idx(donor, viewer);
        let value = &mut self.cells[index].sight_blockers;
        let blocked = *value != 0;
        *value = if add {
            *value + count
        } else {
            value.saturating_sub(count)
        };
        blocked != (*value != 0)
    }

    pub(in crate::state) fn set_war(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        cause: Option<WarCause>,
        turn: u32,
        treaty_turns: u32,
    ) {
        if a == b {
            return;
        }
        self.ensure_player(a);
        self.ensure_player(b);
        let ab = self.idx(a, b);
        let ba = self.idx(b, a);
        let at_war = cause.is_some();
        self.cells[ab].failed_peace_on_defeat = false;
        self.cells[ba].failed_peace_on_defeat = false;
        self.cells[ab].initiated_war = cause;
        self.cells[ba].initiated_war = None;
        self.cells[ab].war_changed_turn = turn;
        self.cells[ba].war_changed_turn = turn;
        self.cells[ab].at_war = at_war;
        self.cells[ba].at_war = at_war;
        if at_war {
            if !self.war_masks[a.index()].contains(b.index()) {
                self.war_starts[a.index()] += 1;
                self.war_starts[b.index()] += 1;
                self.cells[ab].war_initialized = true;
                self.cells[ba].war_initialized = true;
                self.cells[ab].war_score_q8 = 0;
                self.cells[ba].war_score_q8 = 0;
            }
            // OnWarDeclared skips forced emergency and pact responses
            // before testing the declarer's pledge to the receiver.
            if !matches!(cause, Some(WarCause::Emergency | WarCause::DefensivePact)) {
                let mut status = self.promise(b, a, PromiseKind::Troops);
                if let Some(p) = &mut status.promise
                    && !p.expired
                {
                    p.broken = true;
                    self.set_promise(b, a, PromiseKind::Troops, status);
                }
            }
            self.cells[ab].peace_until = 0;
            self.cells[ba].peace_until = 0;
            self.introductions.retain(|m| {
                !((m.human == a && m.computer == b) || (m.human == b && m.computer == a))
            });
            self.cells[ab].expired_alliance_visibility = false;
            self.cells[ba].expired_alliance_visibility = false;
            self.cells[ab].representation = Representation::None;
            self.cells[ba].representation = Representation::None;
            self.cells[ab].history.denounced_on = None;
            self.cells[ba].history.denounced_on = None;
            // ResetDenouncement clears eligibility without dispatching
            // DenounceEnded. Only a statement signal retests the opinion.
            self.set_met(a, b, turn);
            self.cells[ab].open_borders = false;
            self.cells[ba].open_borders = false;
            self.cells[ab].friendship = false;
            self.cells[ba].friendship = false;
            // Working offers close with the session. Enacted items remain
            // registered in both treasuries and resource accounts until
            // Deal::Manager sweeps them after taxation or a new enactment.
            self.deals.retain(|deal| {
                !deal.between(a, b)
                    || (deal.active && !deal.terms.friendship && deal.terms.alliance.is_none())
            });
            self.cells[ab].alliance_kind = None;
            self.cells[ba].alliance_kind = None;
            self.cells[ab].alliance = false;
            self.cells[ba].alliance = false;
            self.war_masks[a.index()].insert(b.index());
            self.war_masks[b.index()].insert(a.index());
            self.open_borders_masks[a.index()].remove(b.index());
            self.open_borders_masks[b.index()].remove(a.index());
        } else {
            self.deals
                .retain(|deal| !deal.between(a, b) || deal.terms.peace.is_none());
            let until = if treaty_turns == 0 {
                0
            } else {
                turn + treaty_turns
            };
            self.cells[ab].peace_until = until;
            self.cells[ba].peace_until = until;
            self.war_masks[a.index()].remove(b.index());
            self.war_masks[b.index()].remove(a.index());
        }
        self.treaties(a, b);
        if !self.at_war(a, b) {
            for (owner, other) in [(a, b), (b, a)] {
                let req = self.requirements(owner, other);
                if req.sampled_meeting {
                    self.requirement(owner, other, Opinion::FriendlyMeeting, true);
                }
                self.requirement(
                    owner,
                    other,
                    Opinion::DefensivePact,
                    req.sampled_pact && !req.sampled_ally,
                );
            }
        }
    }

    pub(in crate::state) fn set_open_borders(
        &mut self,
        host: PlayerId,
        visitor: PlayerId,
        open: bool,
    ) {
        if host == visitor {
            return;
        }
        self.ensure_player(host);
        self.ensure_player(visitor);
        let hv = self.idx(host, visitor);
        self.cells[hv].open_borders = open;
        if open {
            self.open_borders_masks[host.index()].insert(visitor.index());
        } else {
            self.open_borders_masks[host.index()].remove(visitor.index());
        }
    }

    pub(in crate::state) fn add_envoys(
        &mut self,
        sender: PlayerId,
        city_state: PlayerId,
        delta: u16,
    ) {
        self.ensure_player(sender);
        self.ensure_player(city_state);
        let idx = self.idx(sender, city_state);
        self.cells[idx].envoys_sent = self.cells[idx].envoys_sent.saturating_add(delta);
        self.cells[idx].max_envoys_sent = self.cells[idx]
            .max_envoys_sent
            .max(self.cells[idx].envoys_sent);
    }

    pub(in crate::state) fn remove_envoys(
        &mut self,
        sender: PlayerId,
        city_state: PlayerId,
        n: u16,
    ) {
        let i = self.idx(sender, city_state);
        self.cells[i].envoys_sent = self.cells[i].envoys_sent.saturating_sub(n);
    }

    pub(in crate::state) fn record_detonation(&mut self, player: PlayerId, aggressor: PlayerId) {
        self.ensure_player(player);
        self.ensure_player(aggressor);
        let idx = self.idx(player, aggressor);
        self.cells[idx].wartime_detonations += 1;
    }

    pub(in crate::state) fn change_weariness(
        &mut self,
        player: PlayerId,
        rival: PlayerId,
        amount: i32,
    ) {
        let idx = self.idx(player, rival);
        self.cells[idx].weariness = self.cells[idx].weariness.saturating_add(amount).max(0);
    }

    pub(in crate::state) fn add_grievances(
        &mut self,
        against: PlayerId,
        victim: PlayerId,
        amount: i32,
    ) {
        self.ensure_player(against);
        self.ensure_player(victim);
        let idx = self.idx(against, victim);
        let rev = self.idx(victim, against);
        let old = self.cells[idx].grievances;
        let other = self.cells[rev].grievances;
        let unclaimed = std::mem::take(&mut self.cells[idx].unclaimed_grievances)
            + std::mem::take(&mut self.cells[rev].unclaimed_grievances);
        let amount = amount.saturating_add(unclaimed);
        let new = old.saturating_add(amount);
        self.cells[idx].grievances = new;
        if amount != 0 {
            self.cells[idx].cancelled_against = new == other && old > other;
            self.cells[rev].cancelled_against = new == other && old < other;
        } else if old == other && !self.cells[rev].cancelled_against {
            // A positive incident rounded to zero still establishes its holder.
            self.cells[idx].cancelled_against = true;
        }
    }

    pub(in crate::state) fn decay_grievances(
        &mut self,
        against: PlayerId,
        victim: PlayerId,
        delta: i32,
    ) {
        let idx = self.idx(against, victim);
        let rev = self.idx(victim, against);
        if self.cells[idx].grievances == self.cells[rev].grievances
            && !self.cells[idx].cancelled_against
        {
            self.cells[idx].unclaimed_grievances += delta;
        } else {
            self.cells[idx].grievances += delta;
            self.cells[idx].cancelled_against = false;
        }
    }
}

/// A declaration negotiated with another major civilization.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarAgreement {
    pub target: PlayerId,
    pub cause: WarCause,
}

/// Amounts are in whole gold, favor points and stockpile units.
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub gold: u32,
    pub gold_per_turn: u16,
    pub favor: u16,
    /// Strategic stocks transfer once. Luxury copies last for the trade term.
    #[serde(default)]
    pub resources: Vec<(c6_core::ResourceKind, u16)>,
    /// Indices in the receiving player's roster of spies.
    #[serde(default)]
    pub captives: Vec<u16>,
    #[serde(default)]
    pub works: Vec<crate::state::works::WorkIdentity>,
    /// Occupied cities are handled separately through peace terms.
    #[serde(default)]
    pub cities: Vec<c6_core::CityId>,
    /// The payer joins the recipient's existing war.
    #[serde(default)]
    pub third_party_war: Option<WarAgreement>,
    pub open_borders: bool,
}

/// A peace deal settles every occupation between the two parties.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CitySettlement {
    Cede,
    Return,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CityTerm {
    pub city: c6_core::CityId,
    /// The owner when the terms were proposed. A recapture invalidates the proposal.
    pub occupier: PlayerId,
    pub settlement: CitySettlement,
}

/// Each entry consumes the next item of its kind, in that payment's list order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Exchange {
    GiveWork,
    RequestWork,
    GiveCity,
    RequestCity,
    GiveCaptive,
    RequestCaptive,
    PeaceCity,
    GiveGold,
    RequestGold,
    GiveFavor,
    RequestFavor,
    GiveResource,
    RequestResource,
    GiveGoldPerTurn,
    RequestGoldPerTurn,
    GiveOpenBorders,
    RequestOpenBorders,
    Alliance,
}

/// Locked details of an offer as sent. A city's extraction may change before
/// acceptance. A prisoner can be replaced by another agent of the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Attachment {
    /// XP2 resolves a working deal against the owner's original city component.
    City {
        city: c6_core::CityId,
        generation: u32,
    },
    Prisoner {
        owner: PlayerId,
        spy: u16,
        name: crate::state::intelligence::CitizenId,
    },
    Work {
        city: c6_core::CityId,
        work: crate::state::works::WorkIdentity,
    },
    Resource {
        city: c6_core::CityId,
        kind: c6_core::ResourceKind,
        amount: i32,
    },
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    /// Peace is settled first. By default payments precede works, cities,
    /// prisoners and occupation terms, followed by borders and alliance.
    /// An explicit order covers all physical assets alone or every item
    /// including payments, borders and alliance. Resource entries use list order.
    #[serde(default)]
    pub exchange_order: Vec<Exchange>,
    /// Filled by the simulator when proposing. Rebuilt when countering.
    #[serde(default)]
    pub attachments: Vec<Attachment>,
    /// Recorded for both pending tribute and any resulting recurring payment.
    #[serde(default)]
    pub demand: bool,
    /// Both sides agree to declare together.
    #[serde(default)]
    pub joint_war: Option<WarAgreement>,
    #[serde(default)]
    pub peace: Option<Vec<CityTerm>>,
    pub give: Payment,
    pub request: Payment,
    pub friendship: bool,
    pub alliance: Option<c6_rules::Alliance>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deal {
    pub from: PlayerId,
    pub to: PlayerId,
    pub terms: Terms,
    pub active: bool,
    pub expires: u32,
}

impl Deal {
    pub fn partner(&self, actor: PlayerId) -> Option<PlayerId> {
        if self.from == actor {
            Some(self.to)
        } else if self.to == actor {
            Some(self.from)
        } else {
            None
        }
    }

    pub fn between(&self, a: PlayerId, b: PlayerId) -> bool {
        self.partner(a) == Some(b)
    }
}

impl crate::state::GameState {
    /// The relationship survives defeat but XP2 enumerates living majors
    /// for alliance benefits and type availability.
    pub fn living_allies(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = (PlayerId, c6_rules::Alliance)> + '_ {
        self.diplomacy().allies(owner).filter(move |&(id, _)| {
            self.players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == crate::state::PlayerKind::Major)
        })
    }

    pub fn ally_at_level(
        &self,
        owner: PlayerId,
        kind: c6_rules::Alliance,
        level: u8,
    ) -> Option<PlayerId> {
        self.living_allies(owner).find_map(|(other, k)| {
            (k == kind
                && self
                    .diplomacy()
                    .get(owner, other)
                    .alliance_level(self.game_speed())
                    >= level)
                .then_some(other)
        })
    }
}
