// End-to-end testnet demo of capped, revocable pull payments.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { Keypair, Operation, Asset, Address, hash, nativeToScVal, xdr } from '@stellar/stellar-sdk';
import { server, PASSPHRASE, fund, send, call, view, addr, i128, u64, sleep } from './lib.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const WASM = process.env.WASM ?? path.join(here, '../target/wasm32v1-none/release/subscriptions.wasm');
const X = 10_000_000n;
const PERIOD = 15; // seconds, short so the demo can show a second cycle
const log = (...a) => console.log(...a);
const xlm = (n) => Number(n) / 1e7;

const merchant = Keypair.random(), alice = Keypair.random(), keeper = Keypair.random();
for (const k of [merchant, alice, keeper]) await fund(k);
const native = Asset.native().contractId(PASSPHRASE);
const bal = async (k) => view(keeper, native, 'balance', [addr(k.publicKey())]);

const wasm = fs.readFileSync(WASM);
await send(merchant, Operation.uploadContractWasm({ wasm }));
const dep = await send(merchant, Operation.createCustomContract({
  address: new Address(merchant.publicKey()), wasmHash: hash(wasm),
  salt: Buffer.from(hash(Buffer.from(String(Date.now())))), constructorArgs: [],
}));
const subs = Address.fromScVal(dep.result.returnValue).toString();
log('subscriptions contract', subs, '\ndeploy tx              ', dep.hash);

// Merchant publishes a plan: 5 XLM every 15 s, at most 3 charges
const plan = await send(merchant, call(subs, 'create_plan', [
  addr(merchant.publicKey()), addr(native), i128(5n * X), u64(PERIOD), nativeToScVal(3, { type: 'u32' })]));
log('plan created           ', plan.hash);

// Alice approves a bounded allowance (12 XLM) and subscribes
const ledger = (await server.getLatestLedger()).sequence;
const ap = await send(alice, call(native, 'approve', [
  addr(alice.publicKey()), addr(subs), i128(12n * X), nativeToScVal(ledger + 2000, { type: 'u32' })]));
log('alice approves 12 XLM  ', ap.hash);
// Alice signs the plan she expects (struct fields are sorted by name); the call fails if the stored plan differs.
const entry = (k, v) => new xdr.ScMapEntry({ key: xdr.ScVal.scvSymbol(k), val: v });
const expectedPlan = xdr.ScVal.scvMap([
  entry('amount', i128(5n * X)), entry('max_cycles', nativeToScVal(3, { type: 'u32' })),
  entry('merchant', addr(merchant.publicKey())), entry('period', u64(PERIOD)), entry('token', addr(native)),
]);
const sub = await send(alice, call(subs, 'subscribe', [addr(alice.publicKey()), u64(1), expectedPlan]));
log('alice subscribes       ', sub.hash);

const charge = async (label) => {
  try {
    const r = await send(keeper, call(subs, 'charge', [u64(1)]));
    log(`${label} charged       `, r.hash, `| merchant ${xlm(await bal(merchant)).toFixed(2)} XLM`);
    return true;
  } catch (e) {
    const m = String(e.message);
    const why = /Contract, #4\)/.test(m) ? 'NotDue' : /Contract, #5\)/.test(m) ? 'Cancelled' : /Contract, #6\)/.test(m) ? 'Finished' : /Contract, #9\)/.test(m) ? 'token refused: no allowance left' : m.slice(0, 90);
    log(`${label} rejected      `, why);
    return false;
  }
};

const m0 = await bal(merchant);
await charge('cycle 1');                 // due immediately
await charge('too early');               // same period: refused
await sleep((PERIOD + 3) * 1000);
await charge('cycle 2');                 // next period
await sleep((PERIOD + 3) * 1000);

// Alice revokes her allowance; the plan is still active but charges stop
const rv = await send(alice, call(native, 'approve', [
  addr(alice.publicKey()), addr(subs), i128(0n), nativeToScVal(ledger + 2000, { type: 'u32' })]));
log('alice revokes allowance', rv.hash);
await charge('after revoke');
const pulled = (await bal(merchant)) - m0;
log(`\nmerchant received ${xlm(pulled)} XLM in total (2 cycles x 5 XLM); alice never paid more than she approved`);
if (pulled !== 10n * X) process.exitCode = 1;
