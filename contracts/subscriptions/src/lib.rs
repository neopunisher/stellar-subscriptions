#![no_std]
//! subscriptions: capped, revocable pull payments on Stellar.
//!
//! A merchant publishes a **plan** (token, amount, period). A subscriber
//! opts in with `subscribe` and gives this contract a normal SEP-41
//! **allowance** (`approve`) on their token. Anyone (the merchant, a keeper
//! bot) can then call `charge`; the contract moves exactly one plan amount
//! from subscriber to merchant if a period has elapsed.
//!
//! Safety properties for the subscriber:
//! - A plan can never change after creation. A price change is a new plan the
//!   subscriber must opt in to.
//! - At most one charge per period, no back-billing for missed periods.
//! - Total pulled is bounded by the subscriber's own allowance and its expiry.
//! - The subscriber can cancel at any time, and revoking the allowance stops
//!   charges even without cancelling.

use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, token, Address, Env,
};

const DAY_IN_LEDGERS: u32 = 17_280;
const BUMP_TO: u32 = 60 * DAY_IN_LEDGERS;
const BUMP_THRESHOLD: u32 = 30 * DAY_IN_LEDGERS;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    UnknownPlan = 1,
    UnknownSubscription = 2,
    BadPlan = 3,
    NotDue = 4,
    Cancelled = 5,
    Finished = 6,
    PlanMismatch = 7,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub merchant: Address,
    pub token: Address,
    pub amount: i128,
    /// Seconds between charges.
    pub period: u64,
    /// Maximum number of charges per subscription; 0 means unlimited.
    pub max_cycles: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Subscription {
    pub subscriber: Address,
    pub plan_id: u64,
    /// Earliest timestamp of the next charge.
    pub next_due: u64,
    pub charged: u32,
    pub active: bool,
}

#[contracttype]
#[derive(Clone)]
enum Key {
    NextPlan,
    NextSub,
    Plan(u64),
    Sub(u64),
}

#[contractevent]
pub struct PlanCreated {
    #[topic]
    pub plan_id: u64,
    pub merchant: Address,
}

#[contractevent]
pub struct Subscribed {
    #[topic]
    pub sub_id: u64,
    pub plan_id: u64,
    pub subscriber: Address,
}

#[contractevent]
pub struct Charged {
    #[topic]
    pub sub_id: u64,
    pub amount: i128,
    pub cycle: u32,
}

#[contractevent]
pub struct Cancelled {
    #[topic]
    pub sub_id: u64,
}

#[contract]
pub struct Subscriptions;

fn bump(env: &Env, key: &Key) {
    env.storage()
        .persistent()
        .extend_ttl(key, BUMP_THRESHOLD, BUMP_TO);
}

fn next(env: &Env, key: &Key) -> u64 {
    let s = env.storage().instance();
    let id: u64 = s.get(key).unwrap_or(1);
    s.set(key, &(id + 1));
    id
}

#[contractimpl]
impl Subscriptions {
    pub fn create_plan(
        env: Env,
        merchant: Address,
        token: Address,
        amount: i128,
        period: u64,
        max_cycles: u32,
    ) -> Result<u64, Error> {
        merchant.require_auth();
        if amount <= 0 || period == 0 {
            return Err(Error::BadPlan);
        }
        let id = next(&env, &Key::NextPlan);
        let key = Key::Plan(id);
        env.storage().persistent().set(
            &key,
            &Plan {
                merchant: merchant.clone(),
                token,
                amount,
                period,
                max_cycles,
            },
        );
        bump(&env, &key);
        PlanCreated {
            plan_id: id,
            merchant,
        }
        .publish(&env);
        Ok(id)
    }

    /// Opt in to a plan. The first charge is due immediately. The subscriber
    /// must separately `approve` this contract on the plan's token.
    ///
    /// `expected` is the plan the subscriber believes they are joining; it is
    /// part of what they sign, and the call fails with `PlanMismatch` if the
    /// stored plan differs (for example if the plan id was taken by someone
    /// else's plan between the subscriber looking and signing).
    pub fn subscribe(
        env: Env,
        subscriber: Address,
        plan_id: u64,
        expected: Plan,
    ) -> Result<u64, Error> {
        subscriber.require_auth();
        let stored: Plan = env
            .storage()
            .persistent()
            .get(&Key::Plan(plan_id))
            .ok_or(Error::UnknownPlan)?;
        if stored != expected {
            return Err(Error::PlanMismatch);
        }
        let id = next(&env, &Key::NextSub);
        let key = Key::Sub(id);
        let sub = Subscription {
            subscriber: subscriber.clone(),
            plan_id,
            next_due: env.ledger().timestamp(),
            charged: 0,
            active: true,
        };
        env.storage().persistent().set(&key, &sub);
        bump(&env, &key);
        Subscribed {
            sub_id: id,
            plan_id,
            subscriber,
        }
        .publish(&env);
        Ok(id)
    }

    /// Pull one period's payment. Anyone may call this; the money only ever
    /// goes from the subscriber to the plan's merchant, in the plan's amount.
    pub fn charge(env: Env, sub_id: u64) -> Result<(), Error> {
        let key = Key::Sub(sub_id);
        let mut sub: Subscription = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::UnknownSubscription)?;
        if !sub.active {
            return Err(Error::Cancelled);
        }
        let plan: Plan = env
            .storage()
            .persistent()
            .get(&Key::Plan(sub.plan_id))
            .unwrap();
        if plan.max_cycles != 0 && sub.charged >= plan.max_cycles {
            return Err(Error::Finished);
        }
        let now = env.ledger().timestamp();
        if now < sub.next_due {
            return Err(Error::NotDue);
        }
        // The next charge is a full period after this one: one charge per call,
        // no back-billing, and never two charges closer together than `period`.
        sub.next_due = now.saturating_add(plan.period);
        sub.charged += 1;
        env.storage().persistent().set(&key, &sub);
        bump(&env, &key);

        let me = env.current_contract_address();
        token::Client::new(&env, &plan.token).transfer_from(
            &me,
            &sub.subscriber,
            &plan.merchant,
            &plan.amount,
        );
        Charged {
            sub_id,
            amount: plan.amount,
            cycle: sub.charged,
        }
        .publish(&env);
        Ok(())
    }

    /// The subscriber stops the subscription.
    pub fn cancel(env: Env, sub_id: u64) -> Result<(), Error> {
        let key = Key::Sub(sub_id);
        let mut sub: Subscription = env
            .storage()
            .persistent()
            .get(&key)
            .ok_or(Error::UnknownSubscription)?;
        sub.subscriber.require_auth();
        sub.active = false;
        env.storage().persistent().set(&key, &sub);
        Cancelled { sub_id }.publish(&env);
        Ok(())
    }

    pub fn plan(env: Env, plan_id: u64) -> Option<Plan> {
        env.storage().persistent().get(&Key::Plan(plan_id))
    }

    pub fn subscription(env: Env, sub_id: u64) -> Option<Subscription> {
        env.storage().persistent().get(&Key::Sub(sub_id))
    }

    /// True if `charge` would currently go through the contract's own checks
    /// (it does not look at the subscriber's balance or allowance).
    pub fn is_due(env: Env, sub_id: u64) -> bool {
        let Some(sub) = Self::subscription(env.clone(), sub_id) else {
            return false;
        };
        let Some(plan) = Self::plan(env.clone(), sub.plan_id) else {
            return false;
        };
        sub.active
            && (plan.max_cycles == 0 || sub.charged < plan.max_cycles)
            && env.ledger().timestamp() >= sub.next_due
    }
}

#[cfg(test)]
mod test;
