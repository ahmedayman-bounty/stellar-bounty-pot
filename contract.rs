#![no_std]
//! Bounty pots on Stellar: an escrow contract where the reward for a piece of
//! work sits in the contract before anyone starts, and is paid out one accepted
//! finding at a time.
//!
//! The money rule, in one sentence: every pot has its own budget, a payout is
//! checked against that budget and decremented in the same call, and a hunter
//! pulls their own reward, so a payout can never fail because of the hunter's
//! trustlines at the moment the poster accepts.

use soroban_sdk::{
    contract, contracterror, contractimpl, contracttype, panic_with_error, token, Address, Env,
    String, Vec,
};

/// Errors are explicit so a caller can tell a bad state from a bad argument.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    NotFound = 1,
    NotOpen = 2,
    DeadlinePassed = 3,
    DeadlineNotPassed = 4,
    TitleRequired = 5,
    UriRequired = 6,
    HashRequired = 7,
    RewardNotPositive = 8,
    RewardAboveBudget = 9,
    EscrowNotPositive = 10,
    AlreadyAccepted = 11,
    AlreadyClaimed = 12,
    NothingToClaim = 13,
    NotPoster = 14,
    BudgetExhausted = 15,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Status {
    Open,
    Closed,
}

/// One submission against a pot. `hash` is the sha256 of the write-up as
/// published, so the poster can prove the report was not swapped afterwards.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Finding {
    pub hunter: Address,
    pub uri: String,
    pub hash: String,
    pub accepted: bool,
    pub claimed: bool,
}

/// One escrowed bounty.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Pot {
    pub id: u32,
    pub poster: Address,
    pub title: String,
    pub reward: i128,  // per accepted finding, in the escrow token's smallest unit
    pub budget: i128,  // still escrowed for this pot
    pub paid: i128,    // already accepted, waiting to be pulled or pulled
    pub claimed: i128, // already pulled by hunters
    pub deadline: u64, // unix seconds, no new findings after this
    pub status: Status,
    pub findings: Vec<Finding>,
}

#[contracttype]
pub enum DataKey {
    Token,
    NextId,
    Pot(u32),
}

#[contract]
pub struct BountyEscrow;

#[contractimpl]
impl BountyEscrow {
    /// Runs once when the contract is deployed. The token is the asset every
    /// pot is denominated in; on testnet we pass the native XLM Stellar Asset
    /// Contract so a pot can be opened without a trustline.
    pub fn init(env: Env, token: Address) {
        if env.storage().instance().has(&DataKey::Token) {
            panic_with_error!(&env, Error::NotOpen);
        }
        env.storage().instance().set(&DataKey::Token, &token);
        env.storage().instance().set(&DataKey::NextId, &1u32);
    }

    pub fn token(env: Env) -> Address {
        env.storage().instance().get(&DataKey::Token).unwrap()
    }

    /// Open a pot and escrow `escrow` units of the token with the transaction.
    /// Only the poster can open it, and the escrow must cover at least one
    /// reward, otherwise the pot could never pay anything.
    pub fn open(
        env: Env,
        poster: Address,
        title: String,
        reward: i128,
        escrow: i128,
        deadline: u64,
    ) -> u32 {
        poster.require_auth();

        if title.len() == 0 {
            panic_with_error!(&env, Error::TitleRequired);
        }
        if reward <= 0 {
            panic_with_error!(&env, Error::RewardNotPositive);
        }
        if escrow <= 0 {
            panic_with_error!(&env, Error::EscrowNotPositive);
        }
        if reward > escrow {
            panic_with_error!(&env, Error::RewardAboveBudget);
        }
        if deadline <= env.ledger().timestamp() {
            panic_with_error!(&env, Error::DeadlinePassed);
        }

        let id: u32 = env.storage().instance().get(&DataKey::NextId).unwrap();

        // Pull the escrow in before recording the pot, so the contract can
        // never owe money it does not hold.
        let token_addr = Self::token(env.clone());
        token::Client::new(&env, &token_addr).transfer(
            &poster,
            &env.current_contract_address(),
            &escrow,
        );

        let pot = Pot {
            id,
            poster: poster.clone(),
            title,
            reward,
            budget: escrow,
            paid: 0,
            claimed: 0,
            deadline,
            status: Status::Open,
            findings: Vec::new(&env),
        };
        env.storage().persistent().set(&DataKey::Pot(id), &pot);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));
        id
    }

    /// Anyone may submit a finding to an open pot until its deadline. The same
    /// hunter may submit more than once.
    pub fn submit(env: Env, hunter: Address, id: u32, uri: String, hash: String) -> u32 {
        hunter.require_auth();

        if uri.len() == 0 {
            panic_with_error!(&env, Error::UriRequired);
        }
        if hash.len() == 0 {
            panic_with_error!(&env, Error::HashRequired);
        }

        let mut pot = Self::load(&env, id);
        if pot.status != Status::Open {
            panic_with_error!(&env, Error::NotOpen);
        }
        if env.ledger().timestamp() >= pot.deadline {
            panic_with_error!(&env, Error::DeadlinePassed);
        }

        pot.findings.push_back(Finding {
            hunter,
            uri,
            hash,
            accepted: false,
            claimed: false,
        });
        let index = pot.findings.len() - 1;
        env.storage().persistent().set(&DataKey::Pot(id), &pot);
        index
    }

    /// The poster accepts one finding. The reward leaves that pot's budget and
    /// becomes claimable by the hunter; nothing is transferred yet, so a hunter
    /// without a trustline cannot make the poster's transaction fail.
    pub fn accept(env: Env, id: u32, index: u32) {
        let mut pot = Self::load(&env, id);
        pot.poster.require_auth();

        if pot.status != Status::Open {
            panic_with_error!(&env, Error::NotOpen);
        }
        if index >= pot.findings.len() {
            panic_with_error!(&env, Error::NotFound);
        }
        let mut finding = pot.findings.get(index).unwrap();
        if finding.accepted {
            panic_with_error!(&env, Error::AlreadyAccepted);
        }
        if pot.budget < pot.reward {
            panic_with_error!(&env, Error::BudgetExhausted);
        }

        finding.accepted = true;
        pot.findings.set(index, finding);
        pot.budget -= pot.reward;
        pot.paid += pot.reward;
        env.storage().persistent().set(&DataKey::Pot(id), &pot);
    }

    /// The hunter pulls the reward for an accepted finding. Only the hunter can
    /// call it, and only once.
    pub fn claim(env: Env, id: u32, index: u32) {
        let mut pot = Self::load(&env, id);
        if index >= pot.findings.len() {
            panic_with_error!(&env, Error::NotFound);
        }
        let mut finding = pot.findings.get(index).unwrap();
        finding.hunter.require_auth();

        if !finding.accepted {
            panic_with_error!(&env, Error::NothingToClaim);
        }
        if finding.claimed {
            panic_with_error!(&env, Error::AlreadyClaimed);
        }

        finding.claimed = true;
        pot.findings.set(index, finding.clone());
        pot.paid -= pot.reward;
        pot.claimed += pot.reward;
        env.storage().persistent().set(&DataKey::Pot(id), &pot);

        let token_addr = Self::token(env.clone());
        token::Client::new(&env, &token_addr).transfer(
            &env.current_contract_address(),
            &finding.hunter,
            &pot.reward,
        );
    }

    /// The poster closes a pot after its deadline and takes back whatever is
    /// still escrowed. Accepted but unclaimed rewards stay with the contract so
    /// the hunter can still pull them.
    pub fn close(env: Env, id: u32) {
        let mut pot = Self::load(&env, id);
        pot.poster.require_auth();

        if pot.status != Status::Open {
            panic_with_error!(&env, Error::NotOpen);
        }
        if env.ledger().timestamp() < pot.deadline {
            panic_with_error!(&env, Error::DeadlineNotPassed);
        }

        let refund = pot.budget;
        pot.budget = 0;
        pot.status = Status::Closed;
        env.storage().persistent().set(&DataKey::Pot(id), &pot);

        if refund > 0 {
            let token_addr = Self::token(env.clone());
            token::Client::new(&env, &token_addr).transfer(
                &env.current_contract_address(),
                &pot.poster,
                &refund,
            );
        }
    }

    // ---- read only ----

    pub fn pot(env: Env, id: u32) -> Pot {
        Self::load(&env, id)
    }

    pub fn pots_count(env: Env) -> u32 {
        let next: u32 = env.storage().instance().get(&DataKey::NextId).unwrap();
        next - 1
    }

    pub fn findings_count(env: Env, id: u32) -> u32 {
        Self::load(&env, id).findings.len()
    }

    pub fn budget(env: Env, id: u32) -> i128 {
        Self::load(&env, id).budget
    }

    pub fn claimable(env: Env, id: u32, index: u32) -> i128 {
        let pot = Self::load(&env, id);
        if index >= pot.findings.len() {
            return 0;
        }
        let f = pot.findings.get(index).unwrap();
        if f.accepted && !f.claimed {
            pot.reward
        } else {
            0
        }
    }

    fn load(env: &Env, id: u32) -> Pot {
        match env.storage().persistent().get(&DataKey::Pot(id)) {
            Some(p) => p,
            None => panic_with_error!(env, Error::NotFound),
        }
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod test;
