//! Economic::DoTurnActivate allocates the change in treasury, not the
//! balance, once per activation. Q8 accounts retain fractions across turns.
use c6_core::CityId;
use serde::{Deserialize, Serialize};

const PLOTS: usize = 2;
const UNITS: usize = 1;
const PEOPLE: usize = 3;
const RESERVE: usize = 0;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Savings {
    turn: Option<u32>,
    /// Non-positional knowledge lasts beyond tactical target memory.
    #[serde(default)]
    pub(super) armies: Vec<c6_state::espionage::ArmyReport>,
    balance: i64,
    accounts: [i64; 4],
    pub(super) managed: Vec<CityId>,
    pub(super) focused: Vec<CityId>,
    pub(super) bought_plot: Vec<CityId>,
}

fn q8(gold: i64) -> i64 {
    gold * 256 / 100
}

impl Savings {
    pub(super) fn start(&mut self, turn: u32, gold: i64, people: bool) -> bool {
        if self.turn == Some(turn) {
            return false;
        }
        self.turn = Some(turn);
        self.managed.clear();
        self.focused.clear();
        self.bought_plot.clear();
        let balance = q8(gold);
        let income = balance - self.balance;
        self.balance = balance;
        let mut unallocated = income;
        // AiFavoredItems.DefaultSavings, in SavingsTypes collection order.
        for (account, weight) in self.accounts.iter_mut().zip([3, 4, 1, 1]) {
            let share = (income * (256 * weight / 9)) >> 8;
            let new = (*account + share).max(0);
            unallocated -= new - *account;
            *account = new;
        }
        if self.accounts[PLOTS] > 150 * 256 {
            unallocated += self.accounts[PLOTS] - 150 * 256;
            self.accounts[PLOTS] = 150 * 256;
        }
        if !people {
            unallocated += std::mem::take(&mut self.accounts[PEOPLE]);
        }
        self.accounts[RESERVE] += unallocated;
        if self.accounts[RESERVE] < 0 {
            let deficit = -std::mem::take(&mut self.accounts[RESERVE]);
            self.debit_all(deficit);
        }
        true
    }

    fn debit_all(&mut self, mut amount: i64) {
        for account in &mut self.accounts {
            let debit = amount.min(*account);
            *account -= debit;
            amount -= debit;
        }
    }

    /// Economic::CanAfford permits exactly half from reserve for upgrades.
    pub(super) fn can_upgrade(&self, price: i64) -> bool {
        let amount = q8(price);
        let saved = self.accounts[UNITS];
        saved >= amount / 2 && saved + self.accounts[RESERVE] >= amount
    }

    fn debit_with_reserve(&mut self, slot: usize, amount: i64) {
        let debit = self.accounts[slot].min(amount);
        self.accounts[slot] -= debit;
        self.accounts[RESERVE] -= amount - debit;
    }

    pub(super) fn upgrade(&mut self, price: i64) {
        debug_assert!(self.can_upgrade(price));
        let amount = q8(price);
        self.debit_with_reserve(UNITS, amount);
        self.balance -= amount;
    }

    /// Prices have already passed the simulation's legality and balance checks.
    pub(super) fn spend(&mut self, price: i64, plot: bool, emergency: bool) -> bool {
        let amount = q8(price);
        if amount <= 0 || self.balance < amount {
            return false;
        }
        if emergency {
            self.debit_all(amount);
        } else {
            let slot = if plot { PLOTS } else { UNITS };
            let saved = self.accounts[slot];
            let reserve = self.accounts[RESERVE];
            if saved + reserve <= amount || (saved <= amount / 2 && (plot || reserve <= 2 * amount))
            {
                return false;
            }
            self.debit_with_reserve(slot, amount);
        }
        self.balance -= amount;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn upgrades_allow_exact_half_reserve_and_complete_depletion() {
        let mut s = Savings {
            accounts: [30 * 256, 30 * 256, 10 * 256, 0],
            balance: 70 * 256,
            ..Default::default()
        };
        assert!(!s.can_upgrade(6001));
        s.accounts[UNITS] -= 1;
        s.accounts[RESERVE] += 1;
        assert!(!s.can_upgrade(6000));
        s.accounts[UNITS] += 1;
        s.accounts[RESERVE] -= 1;
        assert!(s.can_upgrade(6000));
        s.upgrade(6000);
        assert_eq!(s.accounts, [0, 0, 10 * 256, 0]);
        assert_eq!(s.balance, 10 * 256);
    }

    #[test]
    fn savings_carry_across_turns_and_use_strict_peacetime_thresholds() {
        let mut s = Savings::default();
        s.start(1, 90000, true);
        let before = s.clone();
        s.start(1, 90000, true);
        assert_eq!(s, before);
        assert_eq!(s.accounts.iter().sum::<i64>(), 900 * 256);
        let mut exact = Savings {
            accounts: [400 * 256, 100 * 256, 0, 0],
            balance: 500 * 256,
            ..Default::default()
        };
        assert!(!exact.spend(20000, false, false));
        assert!(exact.spend(20000, false, true));
        assert!(s.spend(20000, false, false));
        let after = s.accounts;
        s.start(2, 70000, true);
        assert_eq!(s.accounts, after);
        s.start(3, 300000, false);
        assert_eq!(s.accounts[PLOTS], 150 * 256);
        assert_eq!(s.accounts[PEOPLE], 0);
        assert_eq!(s.accounts.iter().sum::<i64>(), 3000 * 256);
        s.start(4, 0, false);
        assert_eq!(s.accounts, [0; 4]);
    }
}
