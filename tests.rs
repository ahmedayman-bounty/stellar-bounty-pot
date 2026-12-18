#![cfg(test)]
extern crate std;

use super::*;
use soroban_sdk::{testutils::{Address as _, Ledger}, token, Address, Env, String};

struct Setup {
    env: Env,
    contract: BountyEscrowClient<'static>,
    token: Address,
    poster: Address,
    hunter: Address,
}

fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();

    let contract_id = env.register(BountyEscrow, ());
    let contract = BountyEscrowClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(admin);
    let token = sac.address();

    let poster = Address::generate(&env);
    let hunter = Address::generate(&env);

    token::StellarAssetClient::new(&env, &token).mint(&poster, &1_000);

    contract.init(&token);

    Setup {
        env,
        contract,
        token,
        poster,
        hunter,
    }
}

fn s(env: &Env, v: &str) -> String {
    String::from_str(env, v)
}

#[test]
fn escrow_moves_into_the_contract_and_pays_one_finding() {
    let t = setup();
    let now = t.env.ledger().timestamp();

    let id = t.contract.open(
        &t.poster,
        &s(&t.env, "audit the escrow"),
        &100,
        &500,
        &(now + 86_400),
    );
    assert_eq!(id, 1);

    // the escrow left the poster's account and is held by the contract
    let bal = token::Client::new(&t.env, &t.token);
    assert_eq!(bal.balance(&t.poster), 500);
    assert_eq!(bal.balance(&t.contract.address), 500);
    assert_eq!(t.contract.budget(&id), 500);

    let idx = t.contract.submit(
        &t.hunter,
        &id,
        &s(&t.env, "ipfs://report"),
        &s(&t.env, "sha256:9f2b"),
    );
    assert_eq!(idx, 0);
    assert_eq!(t.contract.findings_count(&id), 1);

    t.contract.accept(&id, &0);

    // accepting reserves the reward but does not move it yet
    assert_eq!(t.contract.budget(&id), 400);
    assert_eq!(t.contract.claimable(&id, &0), 100);
    assert_eq!(bal.balance(&t.hunter), 0);

    t.contract.claim(&id, &0);

    assert_eq!(bal.balance(&t.hunter), 100);
    assert_eq!(t.contract.claimable(&id, &0), 0);
    let pot = t.contract.pot(&id);
    assert_eq!(pot.claimed, 100);
    assert_eq!(pot.paid, 0);
    assert_eq!(pot.budget, 400);
}

#[test]
fn a_finding_cannot_be_paid_twice() {
    let t = setup();
    let now = t.env.ledger().timestamp();
    let id = t
        .contract
        .open(&t.poster, &s(&t.env, "twice"), &100, &500, &(now + 86_400));
    t.contract
        .submit(&t.hunter, &id, &s(&t.env, "u"), &s(&t.env, "h"));

    t.contract.accept(&id, &0);
    t.contract.claim(&id, &0);

    let again = t.contract.try_claim(&id, &0);
    assert!(again.is_err());

    let accept_again = t.contract.try_accept(&id, &0);
    assert!(accept_again.is_err());
}

#[test]
fn close_refunds_only_what_is_left_after_the_deadline() {
    let t = setup();
    let now = t.env.ledger().timestamp();
    let deadline = now + 1_000;
    let id = t
        .contract
        .open(&t.poster, &s(&t.env, "refund"), &100, &500, &deadline);

    t.contract
        .submit(&t.hunter, &id, &s(&t.env, "u"), &s(&t.env, "h"));
    t.contract.accept(&id, &0);
    t.contract.claim(&id, &0);

    // closing before the deadline is refused
    let early = t.contract.try_close(&id);
    assert!(early.is_err());

    t.env.ledger().with_mut(|l| l.timestamp = deadline + 1);
    t.contract.close(&id);

    let bal = token::Client::new(&t.env, &t.token);
    assert_eq!(bal.balance(&t.poster), 900);
    assert_eq!(t.contract.budget(&id), 0);
    assert_eq!(t.contract.pot(&id).status, Status::Closed);
}

#[test]
fn pots_do_not_share_money() {
    let t = setup();
    let now = t.env.ledger().timestamp();

    let a = t
        .contract
        .open(&t.poster, &s(&t.env, "pot a"), &300, &300, &(now + 86_400));
    let b = t
        .contract
        .open(&t.poster, &s(&t.env, "pot b"), &100, &200, &(now + 86_400));

    // 500 minted, 500 escrowed across two pots
    assert_eq!(t.contract.budget(&a), 300);
    assert_eq!(t.contract.budget(&b), 200);

    // spending pot a to zero cannot reach pot b's budget
    t.contract
        .submit(&t.hunter, &a, &s(&t.env, "u"), &s(&t.env, "h"));
    t.contract.accept(&a, &0);
    t.contract.claim(&a, &0);
    assert_eq!(t.contract.budget(&a), 0);

    let broke = t.contract.try_accept(&a, &0);
    assert!(broke.is_err());
    assert_eq!(t.contract.budget(&b), 200);
}

#[test]
fn deadline_stops_new_findings_but_not_payouts() {
    let t = setup();
    let now = t.env.ledger().timestamp();
    let deadline = now + 500;
    let id = t
        .contract
        .open(&t.poster, &s(&t.env, "late"), &100, &500, &deadline);

    t.contract
        .submit(&t.hunter, &id, &s(&t.env, "in time"), &s(&t.env, "h"));

    t.env.ledger().with_mut(|l| l.timestamp = deadline + 10);

    let late = t
        .contract
        .try_submit(&t.hunter, &id, &s(&t.env, "too late"), &s(&t.env, "h"));
    assert!(late.is_err());

    // work that arrived in time can still be accepted and paid
    t.contract.accept(&id, &0);
    t.contract.claim(&id, &0);
    let bal = token::Client::new(&t.env, &t.token);
    assert_eq!(bal.balance(&t.hunter), 100);
}

#[test]
fn open_checks_its_arguments() {
    let t = setup();
    let now = t.env.ledger().timestamp();

    let empty_title = t.contract.try_open(&t.poster, &s(&t.env, ""), &100, &500, &(now + 10));
    assert!(empty_title.is_err());

    let too_much = t
        .contract
        .try_open(&t.poster, &s(&t.env, "x"), &900, &500, &(now + 10));
    assert!(too_much.is_err());

    let past = t
        .contract
        .try_open(&t.poster, &s(&t.env, "x"), &100, &500, &now);
    assert!(past.is_err());

    let zero = t.contract.try_open(&t.poster, &s(&t.env, "x"), &0, &500, &(now + 10));
    assert!(zero.is_err());
}
