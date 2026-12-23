// Shared helpers: RPC client, tx sending, muxed deposit addresses.
import {
  rpc, TransactionBuilder, Networks, Operation, Address, BASE_FEE,
  encodeMuxedContractAddress, nativeToScVal, scValToNative, hash,
} from '@stellar/stellar-sdk';

export const PASSPHRASE = Networks.TESTNET;
export const server = new rpc.Server(process.env.RPC_URL ?? 'https://soroban-testnet.stellar.org');

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/** The per-user deposit address: the hub contract id plus a u64, as a W... strkey. */
export const depositAddress = (hubId, id) => encodeMuxedContractAddress(hubId, String(id));

export const addr = (a) => Address.fromString(a).toScVal();
export const i128 = (n) => nativeToScVal(BigInt(n), { type: 'i128' });
export const u64 = (n) => nativeToScVal(BigInt(n), { type: 'u64' });

export async function fund(kp) {
  for (let t = 0; t < 5; t++) {
    try { await server.requestAirdrop(kp.publicKey()); break; } catch (e) { if (t === 4) throw e; await sleep(3000); }
  }
  for (let i = 0; i < 20; i++) {
    try { await server.getAccount(kp.publicKey()); return; } catch { await sleep(1000); }
  }
  throw new Error('friendbot funding not visible yet');
}

export async function send(kp, op) {
  const acct = await server.getAccount(kp.publicKey());
  let tx = new TransactionBuilder(acct, { fee: BASE_FEE, networkPassphrase: PASSPHRASE })
    .addOperation(op).setTimeout(120).build();
  tx = await server.prepareTransaction(tx);
  tx.sign(kp);
  const res = await server.sendTransaction(tx);
  if (res.status === 'ERROR') throw new Error('send failed: ' + JSON.stringify(res.errorResult));
  for (let i = 0; i < 60; i++) {
    const r = await server.getTransaction(res.hash);
    if (r.status === 'SUCCESS') return { hash: res.hash, result: r };
    if (r.status === 'FAILED') throw new Error('tx failed on-chain: ' + res.hash);
    await sleep(1000);
  }
  throw new Error('timeout ' + res.hash);
}

export const call = (contract, fn, args) =>
  Operation.invokeContractFunction({ contract, function: fn, args });

/** Read-only call through simulation. */
export async function view(kp, contract, fn, args) {
  const acct = await server.getAccount(kp.publicKey());
  const tx = new TransactionBuilder(acct, { fee: BASE_FEE, networkPassphrase: PASSPHRASE })
    .addOperation(call(contract, fn, args)).setTimeout(60).build();
  const sim = await server.simulateTransaction(tx);
  if (rpc.Api.isSimulationError(sim)) throw new Error(fn + ': ' + sim.error);
  return scValToNative(sim.result.retval);
}

/**
 * Find token transfers that were sent to a muxed deposit address of `hubId`.
 * A transfer to W(hub, id) is emitted as topics [transfer, from, hub, asset]
 * with data {amount, to_muxed_id}. Plain transfers (no mux id) carry no
 * attribution and are returned in `unattributed` instead.
 */
export async function scanDeposits(hubId, startLedger, cursor) {
  const hubTopic = Address.fromString(hubId).toScVal().toXDR('base64');
  const filters = [{ type: 'contract', topics: [['*', '*', hubTopic, '*']] }];
  const out = { deposits: [], unattributed: [], cursor, latestLedger: startLedger };
  for (;;) {
    const req = cursor
      ? { cursor, limit: 200, filters }
      : { startLedger, limit: 200, filters };
    const page = await server.getEvents(req);
    out.latestLedger = page.latestLedger;
    for (const e of page.events) {
      const topics = e.topic.map(scValToNative);
      if (topics[0] !== 'transfer' || topics[2] !== hubId) continue;
      const data = scValToNative(e.value);
      const token = e.contractId.toString();
      if (data && typeof data === 'object' && data.to_muxed_id !== undefined && data.to_muxed_id !== null) {
        out.deposits.push({
          eventId: e.id, txHash: e.txHash, token, from: topics[1],
          amount: BigInt(data.amount), muxId: BigInt(data.to_muxed_id),
        });
      } else {
        out.unattributed.push({ eventId: e.id, token, from: topics[1], amount: BigInt(data?.amount ?? data) });
      }
    }
    if (!page.events.length) break;
    out.cursor = page.cursor;
    cursor = page.cursor;
    if (page.events.length < 200) break;
  }
  return out;
}

export const refId = (eventId) => Buffer.from(hash(Buffer.from(eventId)));
