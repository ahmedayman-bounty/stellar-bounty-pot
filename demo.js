// Full end to end on Stellar testnet: deploy the contract, initialise it with
// the native XLM asset contract, then open a pot, submit a finding, accept it
// and claim the reward. Prints every hash so the run can be checked.
const fs = require("fs");
const path = require("path");
const crypto = require("crypto");
const s = require("@stellar/stellar-sdk");

const RPC = "https://soroban-testnet.stellar.org";
const server = new s.rpc.Server(RPC);
const NET = s.Networks.TESTNET;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function send(tx, kp) {
  const prepared = await server.prepareTransaction(tx);
  prepared.sign(kp);
  const res = await server.sendTransaction(prepared);
  if (res.status !== "PENDING" && res.status !== "DUPLICATE") throw new Error(JSON.stringify(res));
  let got = await server.getTransaction(res.hash);
  for (let i = 0; i < 40 && got.status === "NOT_FOUND"; i++) {
    await sleep(1500);
    got = await server.getTransaction(res.hash);
  }
  if (got.status !== "SUCCESS") throw new Error(`tx ${res.hash} ${got.status}`);
  return got;
}

async function invoke(kp, contractId, fn, args) {
  const acct = await server.getAccount(kp.publicKey());
  const tx = new s.TransactionBuilder(acct, { fee: "1000000", networkPassphrase: NET })
    .addOperation(
      s.Operation.invokeContractFunction({
        contract: contractId,
        function: fn,
        args,
      })
    )
    .setTimeout(120)
    .build();
  return send(tx, kp);
}

async function main() {
  const secretPath = path.join(__dirname, "..", ".secret");
  let kp;
  if (fs.existsSync(secretPath)) {
    kp = s.Keypair.fromSecret(fs.readFileSync(secretPath, "utf8").trim());
  } else {
    kp = s.Keypair.random();
    fs.writeFileSync(secretPath, kp.secret(), { mode: 0o600 });
  }
  const pub = kp.publicKey();
  const hunter = s.Keypair.random();
  console.log("poster", pub);
  console.log("hunter", hunter.publicKey());

  try {
    console.log("friendbot poster", (await fetch("https://friendbot.stellar.org/?addr=" + pub)).status);
    console.log("friendbot hunter", (await fetch("https://friendbot.stellar.org/?addr=" + hunter.publicKey())).status);
  } catch (e) {
    console.log("friendbot error", e.message);
  }
  await sleep(3000);

  const wasm = fs.readFileSync(path.join(__dirname, "..", "target", "wasm32v1-none", "release", "bounty_escrow.wasm"));
  const wasmHash = crypto.createHash("sha256").update(wasm).digest();

  let acct = await server.getAccount(pub);
  const upload = await send(
    new s.TransactionBuilder(acct, { fee: "1000000", networkPassphrase: NET })
      .addOperation(s.Operation.uploadContractWasm({ wasm }))
      .setTimeout(120)
      .build(),
    kp
  );
  console.log("UPLOAD", upload.txHash, "wasm", wasmHash.toString("hex"));

  acct = await server.getAccount(pub);
  const salt = crypto.randomBytes(32);
  const deploy = await send(
    new s.TransactionBuilder(acct, { fee: "1000000", networkPassphrase: NET })
      .addOperation(s.Operation.createCustomContract({ address: new s.Address(pub), wasmHash, salt }))
      .setTimeout(120)
      .build(),
    kp
  );
  const contractId = s.Address.fromScVal(deploy.returnValue).toString();
  console.log("DEPLOY", deploy.txHash, "contract", contractId);

  const nativeSac = s.Asset.native().contractId(NET);
  console.log("native SAC", nativeSac);

  const initTx = await invoke(kp, contractId, "init", [new s.Address(nativeSac).toScVal()]);
  console.log("INIT", initTx.txHash);

  const now = Math.floor(Date.now() / 1000);
  const deadline = now + 7 * 24 * 3600;
  const reward = 100_0000000n; // 10 XLM
  const escrow = 500_0000000n; // 50 XLM
  const openTx = await invoke(kp, contractId, "open", [
    new s.Address(pub).toScVal(),
    s.nativeToScVal("audit the escrow contract", { type: "string" }),
    s.nativeToScVal(reward, { type: "i128" }),
    s.nativeToScVal(escrow, { type: "i128" }),
    s.nativeToScVal(deadline, { type: "u64" }),
  ]);
  console.log("OPEN", openTx.txHash);

  const submitTx = await invoke(hunter, contractId, "submit", [
    new s.Address(hunter.publicKey()).toScVal(),
    s.nativeToScVal(1, { type: "u32" }),
    s.nativeToScVal("ipfs://bafy-example-report", { type: "string" }),
    s.nativeToScVal("sha256:9f2b", { type: "string" }),
  ]);
  console.log("SUBMIT", submitTx.txHash);

  const acceptTx = await invoke(kp, contractId, "accept", [
    s.nativeToScVal(1, { type: "u32" }),
    s.nativeToScVal(0, { type: "u32" }),
  ]);
  console.log("ACCEPT", acceptTx.txHash);

  const claimTx = await invoke(hunter, contractId, "claim", [
    s.nativeToScVal(1, { type: "u32" }),
    s.nativeToScVal(0, { type: "u32" }),
  ]);
  console.log("CLAIM", claimTx.txHash);

  const pot = await invoke(kp, contractId, "pot", [s.nativeToScVal(1, { type: "u32" })]);
  console.log("POT", JSON.stringify(pot.returnValue));

  fs.writeFileSync(
    path.join(__dirname, "..", "deploy.json"),
    JSON.stringify(
      {
        network: "testnet",
        contractId,
        poster: pub,
        hunter: hunter.publicKey(),
        nativeSac,
        txs: {
          upload: upload.txHash,
          deploy: deploy.txHash,
          init: initTx.txHash,
          open: openTx.txHash,
          submit: submitTx.txHash,
          accept: acceptTx.txHash,
          claim: claimTx.txHash,
        },
        wasmHash: wasmHash.toString("hex"),
      },
      null,
      2
    )
  );
  console.log("wrote deploy.json");
}

main().catch((e) => {
  console.error("FAILED", e.message);
  process.exit(1);
});
