#![cfg(test)]
use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::{StellarAssetClient, TokenClient},
    Address, Env,
};

const PERIOD: u64 = 1_000;

struct T {
    env: Env,
    c: SubscriptionsClient<'static>,
    cid: Address,
    token: Address,
    tok: TokenClient<'static>,
    merchant: Address,
    alice: Address,
}

fn setup() -> T {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(10_000);
    let cid = env.register(Subscriptions, ());
    let c = SubscriptionsClient::new(&env, &cid);
    let token = env
        .register_stellar_asset_contract_v2(Address::generate(&env))
        .address();
    let tok = TokenClient::new(&env, &token);
    let alice = Address::generate(&env);
    StellarAssetClient::new(&env, &token).mint(&alice, &10_000);
    let env2 = env.clone();
    T {
        env: env2,
        c,
        cid,
        token,
        tok,
        merchant: Address::generate(&env),
        alice,
    }
}

fn with_plan(t: &mut T, max_cycles: u32) -> (u64, u64) {
    t.merchant = Address::generate(&t.env);
    let plan =
        t.c.create_plan(&t.merchant, &t.token, &100, &PERIOD, &max_cycles);
    let exp = t.env.ledger().sequence() + 1_000;
    t.tok.approve(&t.alice, &t.cid, &10_000, &exp);
    let p = t.c.plan(&plan).unwrap();
    let sub = t.c.subscribe(&t.alice, &plan, &p);
    (plan, sub)
}

fn advance(t: &T, secs: u64) {
    t.env
        .ledger()
        .set_timestamp(t.env.ledger().timestamp() + secs);
}

#[test]
fn first_charge_is_due_immediately_then_waits_a_period() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 0);
    t.c.charge(&sub);
    assert_eq!(t.tok.balance(&t.merchant), 100);
    assert_eq!(t.tok.balance(&t.alice), 9_900);
    assert_eq!(t.c.try_charge(&sub), Err(Ok(Error::NotDue)));
    advance(&t, PERIOD - 1);
    assert_eq!(t.c.try_charge(&sub), Err(Ok(Error::NotDue)));
    advance(&t, 1);
    t.c.charge(&sub);
    assert_eq!(t.tok.balance(&t.merchant), 200);
}

#[test]
fn missed_periods_are_not_back_billed() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 0);
    t.c.charge(&sub);
    advance(&t, PERIOD * 5 + 10); // five periods missed
    t.c.charge(&sub);
    assert_eq!(t.tok.balance(&t.merchant), 200); // one charge, not six
    assert_eq!(t.c.try_charge(&sub), Err(Ok(Error::NotDue)));
}

#[test]
fn max_cycles_stops_charges() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 2);
    t.c.charge(&sub);
    advance(&t, PERIOD);
    t.c.charge(&sub);
    advance(&t, PERIOD);
    assert_eq!(t.c.try_charge(&sub), Err(Ok(Error::Finished)));
    assert!(!t.c.is_due(&sub));
}

#[test]
fn cancel_stops_charges() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 0);
    t.c.cancel(&sub);
    assert_eq!(t.c.try_charge(&sub), Err(Ok(Error::Cancelled)));
    assert_eq!(t.tok.balance(&t.merchant), 0);
}

#[test]
fn allowance_bounds_total_pulled() {
    let mut t = setup();
    t.merchant = Address::generate(&t.env);
    let plan = t.c.create_plan(&t.merchant, &t.token, &100, &PERIOD, &0);
    let exp = t.env.ledger().sequence() + 1_000;
    t.tok.approve(&t.alice, &t.cid, &150, &exp); // only 1.5 charges worth
    let p = t.c.plan(&plan).unwrap();
    let sub = t.c.subscribe(&t.alice, &plan, &p);
    t.c.charge(&sub);
    advance(&t, PERIOD);
    assert!(t.c.try_charge(&sub).is_err());
    assert_eq!(t.tok.balance(&t.merchant), 100);
}

#[test]
fn revoking_the_allowance_stops_charges_without_cancelling() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 0);
    t.c.charge(&sub);
    let exp = t.env.ledger().sequence() + 1_000;
    t.tok.approve(&t.alice, &t.cid, &0, &exp);
    advance(&t, PERIOD);
    assert!(t.c.try_charge(&sub).is_err());
    assert_eq!(t.tok.balance(&t.merchant), 100);
}

#[test]
fn anyone_can_trigger_a_charge_but_money_only_goes_to_the_merchant() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 0);
    t.c.charge(&sub); // called with no particular caller auth
    assert_eq!(t.tok.balance(&t.merchant), 100);
    assert_eq!(t.tok.balance(&t.cid), 0);
}

#[test]
fn bad_plans_and_unknown_ids_rejected() {
    let t = setup();
    let m = Address::generate(&t.env);
    assert_eq!(
        t.c.try_create_plan(&m, &t.token, &0, &PERIOD, &0),
        Err(Ok(Error::BadPlan))
    );
    assert_eq!(
        t.c.try_create_plan(&m, &t.token, &1, &0, &0),
        Err(Ok(Error::BadPlan))
    );
    assert_eq!(
        t.c.try_subscribe(
            &t.alice,
            &42,
            &Plan {
                merchant: t.merchant.clone(),
                token: t.token.clone(),
                amount: 1,
                period: 1,
                max_cycles: 0
            }
        ),
        Err(Ok(Error::UnknownPlan))
    );
    assert_eq!(t.c.try_charge(&42), Err(Ok(Error::UnknownSubscription)));
    assert_eq!(t.c.try_cancel(&42), Err(Ok(Error::UnknownSubscription)));
}

#[test]
fn plans_cannot_change_so_subscribers_keep_their_price() {
    let mut t = setup();
    let (plan, _) = with_plan(&mut t, 0);
    let p = t.c.plan(&plan).unwrap();
    assert_eq!((p.amount, p.period), (100, PERIOD));
    // there is no function that edits a plan; a new price is a new plan id
    let p2 = t.c.create_plan(&t.merchant, &t.token, &500, &PERIOD, &0);
    assert_ne!(plan, p2);
    assert_eq!(t.c.plan(&plan).unwrap().amount, 100);
}

#[test]
fn charges_are_at_least_one_period_apart_even_when_late() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 0);
    t.c.charge(&sub);
    advance(&t, PERIOD * 5 + PERIOD - 1); // charged very late
    t.c.charge(&sub);
    advance(&t, 1); // one second later: not due, the next charge is a full period away
    assert_eq!(t.c.try_charge(&sub), Err(Ok(Error::NotDue)));
    advance(&t, PERIOD - 1);
    t.c.charge(&sub);
    assert_eq!(t.tok.balance(&t.merchant), 300);
}

#[test]
fn subscribe_fails_if_the_plan_is_not_the_one_expected() {
    let mut t = setup();
    let (plan, _) = with_plan(&mut t, 0);
    let mut wrong = t.c.plan(&plan).unwrap();
    wrong.amount = 99;
    assert_eq!(
        t.c.try_subscribe(&t.alice, &plan, &wrong),
        Err(Ok(Error::PlanMismatch))
    );
    let mut other = t.c.plan(&plan).unwrap();
    other.merchant = Address::generate(&t.env);
    assert_eq!(
        t.c.try_subscribe(&t.alice, &plan, &other),
        Err(Ok(Error::PlanMismatch))
    );
}

#[test]
fn allowance_is_shared_between_plans() {
    let mut t = setup();
    let (_, sub_a) = with_plan(&mut t, 0);
    let plan_b = t.c.create_plan(&t.merchant, &t.token, &100, &1, &0);
    let pb = t.c.plan(&plan_b).unwrap();
    let sub_b = t.c.subscribe(&t.alice, &plan_b, &pb);
    // Shrink the single allowance to exactly two charges.
    let exp = t.env.ledger().sequence() + 1_000;
    t.tok.approve(&t.alice, &t.cid, &200, &exp);
    t.c.charge(&sub_b);
    advance(&t, 1);
    t.c.charge(&sub_b);
    // Plan A's first charge now fails: the fast plan used the whole allowance.
    assert!(t.c.try_charge(&sub_a).is_err());
}

#[test]
fn cancel_needs_the_subscribers_authorization() {
    let mut t = setup();
    let (_, sub) = with_plan(&mut t, 0);
    t.env.set_auths(&[]);
    assert!(t.c.try_cancel(&sub).is_err());
    assert!(t.c.subscription(&sub).unwrap().active);
    t.env.mock_all_auths();
    t.c.cancel(&sub);
    assert!(!t.c.subscription(&sub).unwrap().active);
}
