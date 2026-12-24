<p align="center"><img src=".github/banner.png" alt="stellar-subscriptions" width="100%"></p>

# subscriptions: capped, revocable pull payments on Stellar

Recurring payments without handing anyone your keys. A merchant publishes a plan, a subscriber opts in and gives the contract a normal SEP-41 **allowance**, and anyone (the merchant, a keeper bot) can trigger each charge once per period.

Built for Stellar Hacks: Full Orbit.

**Why Stellar:** Soroban tokens follow the SEP-41 allowance model, so a subscriber's spending limit is enforced by the token itself, not by trusting the merchant.

## Who it is for

SaaS and API billing, rent and membership payments, creator subscriptions, anything where a payee needs to pull a fixed amount on a schedule and the payer wants firm limits.

## Why it is safe for the subscriber

- **Plans are immutable, and you sign the plan you expect.** `subscribe` takes the full plan (merchant, token, amount, period, max cycles) as an argument and fails with `PlanMismatch` if the stored plan differs, so a wrong or not-yet-created plan id cannot capture your subscription. A price change is a new plan the subscriber must opt in to.
- **Each subscription is charged at least one period apart.** After each charge the next one is due a full period later, so a late charge is never followed by a quick second one, and missed periods are not back-billed. Keeper delays shift the schedule later, never earlier.
- **Bounded by your own allowance.** Total pulled can never exceed the allowance and expiry you set on the token. That allowance belongs to the whole contract, not to one plan (see limits). Revoking it (`approve 0`) stops charges even without cancelling.
- **Money only moves subscriber → plan merchant, in the plan amount.** Anyone may call `charge`, so no operator key is needed.
- `max_cycles` ends a plan after N charges. The subscriber can `cancel` at any time.

## What works (verified on testnet)

- `contracts/subscriptions`: `create_plan`, `subscribe`, `charge`, `cancel`, views `plan`, `subscription`, `is_due`. 13 unit tests.
- `demo/demo.mjs`: end-to-end run on testnet with the native XLM token contract.

### Testnet proof (run of 2026-12-23)

| Item | Value |
| --- | --- |
| Contract | `CDCKZF6LA6FQRVJSWNTFJT3UJGHESOVT77SF4VCTJ5YOCF7MIO5J6FPR` |
| Deploy tx | `c399cae452060df854662bf1bd7bead4a302dcf947453671d6be9af1ad7105fb` |
| Plan created (5 XLM every 15 s, max 3) | `eae10da76c0d41f853b6a1a3910d25f3fe4b6a0b5a8ce268965eb948fcc10215` |
| Subscriber approves 12 XLM | `47f712ce85e3760e3b52a62ba3a26e74c39991090b6c41062bb12eca12233e76` |
| Subscribe (signs the expected plan) | `259238c1aeabce70cc077e5da3a7c6cec948abd1036ce61c63ee2728a33821de` |
| Charge, cycle 1 | `4b4182ee4d38b78006ee57d7a6b0b39ab769315b5638a8cbc7ff5505e7df8d69` |
| Charge, cycle 2 | `c29807da509df3e981448042b806a88d4c2f4fc382bd4bc3d011fb8ade7c7432` |
| Subscriber revokes allowance | `bb74944b172b590f679093846bbd0b99dec5e2290ca77c73b983d60819b360d7` |

In the same run an immediate second charge was rejected as `NotDue`, and a charge after the allowance was revoked was refused by the token. The merchant received exactly 10 XLM.

## How to run

**One command:** `make demo` (builds, installs dependencies and runs the demo; needs Rust and Node 22.12+; `make test` runs the unit tests only). The step-by-step version is below.

Requirements: Rust with the `wasm32v1-none` target, Node 22.12+.

```sh
rustup target add wasm32v1-none
export STELLAR_CLI_VERSION=30.0.1   # soroban-sdk 30 needs this outside the stellar CLI

cargo test                                          # unit tests
cargo build --release --target wasm32v1-none        # build the wasm
cd demo && npm install && node demo.mjs             # testnet demo (takes about a minute: it waits two 15 s periods)
```

No secrets needed; the demo creates and friendbot-funds throwaway accounts. Optional: `RPC_URL`, `WASM`. If Node's fetch needs a proxy in your environment, set `NODE_USE_ENV_PROXY=1`.

## Honest limits

- **No delegated auth.** This was first pitched as using Protocol 27 delegated authentication. On inspection that feature is for smart accounts forwarding authorization to other signers, not for pull payments, so this uses the standard SEP-41 allowance instead.
- **The allowance is shared across all of a subscriber's plans.** If Alice joins two plans, both draw from the one allowance she gave this contract, so a fast plan can use up the allowance meant for a slower one, and cancelling one subscription does not reduce it. Approve only what you are willing to spend across all plans.
- **Schedule drift:** the next due time is the charge time plus one period, so a late keeper pushes every later charge later. Skipped periods are never billed.
- Plan and contract storage have no TTL extension beyond the subscription entry itself; a long-idle plan may need restoring. A merchant cannot retire a plan, and a `period` near the u64 maximum means the next charge is effectively never due.
- The same subscriber can subscribe to the same plan more than once; each subscription has its own schedule, and the allowance still bounds the total.
- `cancel` and `max_cycles` are unit-tested but not shown in the testnet demo.
- A failed charge (no balance or allowance) just fails the transaction. There is no grace period, retry schedule or dunning logic.
- One token per plan, fixed amount; no usage-based billing, trials or proration.
- Time is the ledger close timestamp (seconds); a charge can land slightly after its due time.
- No front end. The demo drives the contract from a script.
- Unaudited. Testnet only.
