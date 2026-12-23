# subscriptions: capped, revocable pull payments on Stellar

Recurring payments without handing anyone your keys. A merchant publishes a plan, a subscriber opts in and gives the contract a normal SEP-41 **allowance**, and anyone (the merchant, a keeper bot) can trigger each charge once per period.

Built for Stellar Hacks: Full Orbit.

**Why Stellar:** Soroban tokens follow the SEP-41 allowance model, so a subscriber's spending limit is enforced by the token itself, not by trusting the merchant.

## Who it is for

SaaS and API billing, rent and membership payments, creator subscriptions, anything where a payee needs to pull a fixed amount on a schedule and the payer wants firm limits.

## Why it is safe for the subscriber

- **Plans are immutable.** A price change is a new plan the subscriber must opt in to.
- **At most one charge per schedule slot.** Missed periods are not back-billed in bulk, but the schedule stays on its original grid, so after a long gap the first late charge can be followed by one more charge shortly after (see limits).
- **Bounded by your own allowance.** Total pulled can never exceed the allowance and expiry you set on the token. That allowance belongs to the whole contract, not to one plan (see limits). Revoking it (`approve 0`) stops charges even without cancelling.
- **Money only moves subscriber → plan merchant, in the plan amount.** Anyone may call `charge`, so no operator key is needed.
- `max_cycles` ends a plan after N charges. The subscriber can `cancel` at any time.

## What works (verified on testnet)

- `contracts/subscriptions`: `create_plan`, `subscribe`, `charge`, `cancel`, views `plan`, `subscription`, `is_due`. 9 unit tests.
- `demo/demo.mjs`: end-to-end run on testnet with the native XLM token contract.

### Testnet proof (run of 2026-12-21)

| Item | Value |
| --- | --- |
| Contract | `CDNSM7NGAOCPLT4Y2TQPBVRFKLLVHKTCBRFDUFCPTQMZTQ6LU2Q4AF3E` |
| Deploy tx | `e55914e753ffdc4e63c1be98f0a7b77f273e816a1f66504cb150a9ffb6844791` |
| Plan created (5 XLM every 15 s, max 3) | `ef6773e38f1e4694292a61801de50514cb2cf21bd3713cd98443514dfc1ada60` |
| Subscriber approves 12 XLM | `b635f1bd1b3a7c55503ee718672a303ae971f6030232e6e6f8964da9bc3144b4` |
| Subscribe | `de6871fe076ad5c747a36169737bd58f6fc47878396376e2b90cb7b41b25db72` |
| Charge, cycle 1 | `06402047d6811b4fc524153c6ebe0a612f3be6c35ff97b1fd16a817598724504` |
| Charge, cycle 2 | `bdf75c23415b957a4239744dd555555b4234288978e07ed502c2c37037633627` |
| Subscriber revokes allowance | `24201632022c7a2b0c4de82c1177db8b6524ae4f4a04b9d68fe7b322704e94dd` |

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
- **Catch-up after a gap:** the next due time moves forward on a fixed grid, so after a long gap one charge can be followed by a second shortly afterwards (never more than one per call, and never for periods that were fully skipped).
- Plan and contract storage have no TTL extension beyond the subscription entry itself; a long-idle plan may need restoring. A merchant cannot retire a plan, and a `period` near the u64 maximum makes charges abort.
- `cancel` and `max_cycles` are unit-tested but not shown in the testnet demo.
- A failed charge (no balance or allowance) just fails the transaction. There is no grace period, retry schedule or dunning logic.
- One token per plan, fixed amount; no usage-based billing, trials or proration.
- Time is the ledger close timestamp (seconds); a charge can land slightly after its due time.
- No front end. The demo drives the contract from a script.
- Unaudited. Testnet only.
