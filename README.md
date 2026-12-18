# questpot on Stellar

Escrowed bounty pots on Stellar. A poster puts the reward into a Soroban contract
before anyone starts work, and the contract pays it out one accepted finding at a
time. Built for Stellar Hacks: Full Orbit.

## Live on testnet

Contract: `CC3SHH2CVZXUJSTNRGR2OVQ3HCGXWH64BOZF5MSKTS44ADUEBBON6W7M`

https://stellar.expert/explorer/testnet/contract/CC3SHH2CVZXUJSTNRGR2OVQ3HCGXWH64BOZF5MSKTS44ADUEBBON6W7M

Seven transactions ran the whole product end to end. Each one is a real testnet
transaction you can open on stellar.expert:

| Step | Transaction |
| --- | --- |
| Upload the contract wasm | `dc24f69ba63c8e5bd6d1ee037d99ac441a26e9794a8217714b672b6c153b1f3e` |
| Deploy the contract | `12bcb2f81cf2fd9aefa22d64e05892ad01bed0137b22eeefa1d1f983482f2754` |
| Init with the XLM asset contract | `ecc6fa827199349169dee57b09dc7ad146bba64d12fd53348c4be9a31433b3f8` |
| Open pot 1, 50 XLM escrowed | `7428860192a56bd1b50463370021e419c663db11ea8d991ba1ad961acf78a576` |
| Hunter submits finding 0 | `d57bc062b2077435c2014002f5b751551c654116662a5636701fe75a226b355d` |
| Poster accepts finding 0 | `c8b74cf27e44c7b88167ac918950f60bf58fc706a14bcf1f3bb15d7508069210` |
| Hunter claims 10 XLM | `7efdd37c0192ea460ce132818828dddcdcc8d91167a79424de731582af01c4f2` |

After that run the contract reports pot 1 with a budget of 40 XLM, 10 XLM claimed,
and one finding marked accepted and claimed. `deploy.json` holds the same facts in
machine readable form.

App: https://ahmedayman-bounty.github.io/stellar-bounty-pot/

## The problem

A bounty usually runs on trust. The hunter does the work and hopes to be paid. This
removes that half of the trust: the coins are on chain before the work starts, the
payout rule is public code, and the poster cannot promise a reward it does not hold.

## How it works

1. `open(poster, title, reward, escrow, deadline)` moves `escrow` into the contract
   and records a pot whose budget is that escrow.
2. `submit(hunter, id, uri, hash)` records a finding. Anyone may submit, more than
   once, until the deadline. The hash is the sha256 of the write-up, so a report
   cannot be swapped after it was submitted.
3. `accept(id, index)` is the poster's call. The reward leaves that pot's budget and
   becomes claimable by the hunter.
4. `claim(id, index)` is the hunter's call. The reward is transferred to them.
5. `close(id)` after the deadline refunds whatever is still in that pot's budget.
   Accepted but unclaimed rewards stay in the contract, so a hunter can always
   still pull what they were promised.

## Why pull payments

Accepting and paying are two calls on purpose. If `accept` pushed the money to the
hunter, the poster's transaction would fail whenever the hunter had not set up a
trustline for the asset yet, which is a failure the poster cannot fix. Splitting it
means the poster's accept always succeeds, and the hunter's claim is their own
transaction to make.

## What the contract enforces

- Pots never share money. Every payout is checked against that pot's own budget and
  decremented in the same call, so a pot that runs dry cannot reach another pot's
  escrow, and `close` refunds only what is left of its own.
- A finding can be accepted once and claimed once.
- The deadline stops new findings. It does not erase work that arrived in time.
- `open` requires a title, a positive reward, a reward no larger than the escrow, a
  positive escrow, and a deadline in the future.

## Build and test

```
STELLAR_CLI_VERSION=30.0.0 cargo test
STELLAR_CLI_VERSION=30.0.0 cargo build --target wasm32v1-none --release
```

The environment variable is only there because soroban-sdk 30 refuses to build a
contract without a stellar-cli version present; the build itself is plain cargo.
Six tests run against the contract with the Soroban test environment:

- escrow moves into the contract and one finding is paid
- a finding cannot be paid twice
- close refunds only what is left after the deadline
- pots do not share money
- the deadline stops new findings but not payouts
- open checks its arguments

## Deploy and exercise it

`scripts/demo.js` does everything: it funds a poster and a hunter through friendbot,
uploads the wasm, deploys the contract, initialises it with the native XLM asset
contract, opens a pot, submits a finding, accepts it and claims it.

```
npm install
node scripts/demo.js
```

## Read it from a browser

The app in `app/index.html` reads the contract over the Stellar RPC with the
official SDK and renders the pots, their budgets and their findings. If the RPC
cannot be reached it shows the last state it read and labels it as a snapshot.

## Licence

MIT.
