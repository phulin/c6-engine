//! Economic::DoTurnActivate allocates the change in treasury, not the
//! balance, once per activation. Q8 accounts retain fractions across turns.
use c6_core::Q8;
use serde::{Deserialize, Serialize};

const PLOTS: usize = 2;
const UNITS: usize = 1;
const PEOPLE: usize = 3;
const RESERVE: usize = 0;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Savings {
    pub(in crate::npc) gold_bonus: i64,
    pub(super) trade: super::trade::Trade,
    pub(super) refits: super::refit::Triggers,
    balance: i64,
    accounts: [i64; 4],
}

fn q8(gold: i64) -> i64 {
    Q8::from_hundredths(gold).0
}

impl Savings {
    pub(super) fn allocate(&mut self, balance: i64, people: bool) -> i64 {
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
        // DoTurnActivate retains the opening loss across all purchases.
        (-income).max(0)
    }

    pub(super) fn maintenance_needed(loss: i64, balance: i64) -> i64 {
        if balance < 3 * loss { loss } else { 0 }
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

    /// The triggered order bypasses the ordinary Military half-price gate.
    /// Drawing from unrelated accounts requires strictly more than the price.
    pub(super) fn try_upgrade(&mut self, price: i64) -> bool {
        let amount = q8(price);
        if self.accounts[UNITS] + self.accounts[RESERVE] >= amount {
            self.debit_with_reserve(UNITS, amount);
        } else if self.balance > amount {
            self.debit_all(amount);
        } else {
            return false;
        }
        self.balance -= amount;
        true
    }

    /// Prices have already passed the simulation's legality and balance checks.
    pub(super) fn spend(&mut self, price: i64, emergency: bool) -> bool {
        let amount = q8(price);
        if amount <= 0 || self.balance < amount {
            return false;
        }
        if emergency {
            self.debit_all(amount);
        } else {
            let slot = UNITS;
            let saved = self.accounts[slot];
            let reserve = self.accounts[RESERVE];
            if saved + reserve <= amount || (saved <= amount / 2 && reserve <= 2 * amount) {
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
    fn maintenance_uses_the_opening_loss_and_post_purchase_balance_in_ticks() {
        let mut s = Savings::default();
        s.allocate(320 * 256, true);
        let loss = s.allocate(280 * 256, true);
        assert_eq!(loss, 40 * 256);
        assert!(s.spend(16_000, false));
        assert_eq!(Savings::maintenance_needed(loss, s.balance), 0);
        assert_eq!(Savings::maintenance_needed(loss, s.balance - 1), loss);
        assert_eq!(s.allocate(120 * 256 - 1, true), 1);
        assert_eq!(s.accounts.iter().sum::<i64>(), 120 * 256 - 1);
    }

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
        s.allocate(q8(90000), true);
        let before = s.clone();
        s.allocate(q8(90000), true);
        assert_eq!(s, before);
        assert_eq!(s.accounts.iter().sum::<i64>(), 900 * 256);
        let mut exact = Savings {
            accounts: [400 * 256, 100 * 256, 0, 0],
            balance: 500 * 256,
            ..Default::default()
        };
        assert!(!exact.spend(20000, false));
        assert!(exact.spend(20000, true));
        assert!(s.spend(20000, false));
        let after = s.accounts;
        s.allocate(q8(70000), true);
        assert_eq!(s.accounts, after);
        s.allocate(q8(300000), false);
        assert_eq!(s.accounts[PLOTS], 150 * 256);
        assert_eq!(s.accounts[PEOPLE], 0);
        assert_eq!(s.accounts.iter().sum::<i64>(), 3000 * 256);
        s.allocate(0, false);
        assert_eq!(s.accounts, [0; 4]);
    }
}

#[cfg(test)]
#[test]
fn triggered_upgrade_depletes_reserve_but_other_accounts_require_a_surplus() {
    let mut s = Savings {
        balance: 60 * 256,
        accounts: [50 * 256, 10 * 256, 0, 0],
        ..Default::default()
    };
    assert!(!s.can_upgrade(6000));
    assert!(s.try_upgrade(6000));
    assert_eq!(s.balance, 0);
    assert_eq!(s.accounts, [0; 4]);

    s.balance = 60 * 256;
    s.accounts = [15 * 256; 4];
    let before = s.clone();
    assert!(!s.try_upgrade(6000));
    assert_eq!(s, before);
    s.accounts[PEOPLE] += 1;
    s.balance += 1;
    assert!(s.try_upgrade(6000));
    assert_eq!(s.accounts, [0, 0, 0, 1]);
    assert_eq!(s.balance, 1);
}
