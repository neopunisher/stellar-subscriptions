// Shared helpers: RPC client, tx sending, read-only calls.
import {
  rpc, TransactionBuilder, Networks, Operation, Address, BASE_FEE,
  nativeToScVal, scValToNative,
} from '@stellar/stellar-sdk';

export const PASSPHRASE = Networks.TESTNET;
export const server = new rpc.Server(process.env.RPC_URL ?? 'https://soroban-testnet.stellar.org');

export const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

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

