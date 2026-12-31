/** The package as a whole: loading, secrets, errors, type declarations, worker threads. */
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { cpSync, mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { describe, it } from "node:test";
import { inspect, promisify } from "node:util";
import { Worker } from "node:worker_threads";
import {
  createPool,
  drain,
  HanaError,
  open,
  PACKAGE_DIR,
  PASSWORD,
  startStandin,
  temporaryDirectory,
  values,
} from "./helpers/standin.mjs";

const run = promisify(execFile);

/** A copy of the built package without any `node_modules` around it. */
function installed(t) {
  const root = temporaryDirectory(t);
  const target = join(root, "node_modules", "pyhdb-rs");
  mkdirSync(target, { recursive: true });
  for (const entry of ["package.json", "dist", "native"]) {
    cpSync(join(PACKAGE_DIR, entry), join(target, entry), { recursive: true });
  }
  return root;
}

async function script(directory, source) {
  writeFileSync(join(directory, "main.mjs"), source);
  return run(process.execPath, [join(directory, "main.mjs")], { cwd: directory });
}

describe("package", () => {
  it("loads and reads raw chunks without either peer dependency", async (t) => {
    const standin = await startStandin(t);
    const { stdout } = await script(
      installed(t),
      `import { connect } from "pyhdb-rs";
       const connection = await connect({ url: ${JSON.stringify(standin.url)} });
       let bytes = 0;
       for await (const chunk of await connection.query("SELECT * FROM ROWS_3")) bytes += chunk.length;
       await connection.close();
       console.log(bytes > 0);`,
    );
    assert.equal(stdout.trim(), "true");
  });

  it("names the platform when there is no binary for it", async (t) => {
    await assert.rejects(
      script(
        installed(t),
        `Object.defineProperty(process, "platform", { value: "sunos" });
         await import("pyhdb-rs");`,
      ),
      /sunos/,
    );
  });

  it("shows no credentials through inspect, String or JSON of any public object", async (t) => {
    const { standin, connection } = await open(t);
    const pool = createPool({ url: standin.url });
    t.after(() => pool.close());
    const result = await connection.query("SELECT * FROM ROWS_3");
    const error = await connection.execute("SELECT FAIL_QUERY").catch((caught) => caught);
    for (const object of [connection, pool, result, error]) {
      const shown = [
        inspect(object, { depth: 10, showHidden: true }),
        String(object),
        JSON.stringify(object),
      ];
      assert.ok(!shown.join("\n").includes(PASSWORD), shown.join("\n"));
    }
    await drain(result);
  });

  it("exports HanaError as a subclass of Error", async (t) => {
    const { connection } = await open(t);
    const error = await connection.execute("SELECT FAIL_QUERY").catch((caught) => caught);
    assert.ok(error instanceof HanaError && error instanceof Error);
    assert.equal(error.name, "HanaError");
  });

  it("survives the termination of a worker with a statement pending", async (t) => {
    const { standin, connection } = await open(t);
    const worker = new Worker(
      `const { workerData, parentPort } = require("node:worker_threads");
       import(workerData.entry).then(async ({ connect }) => {
         const connection = await connect({ url: workerData.url });
         connection.execute("UPDATE T SET A = SLEEP_1000");
         setTimeout(() => parentPort.postMessage("pending"), 200);
       });`,
      { eval: true, workerData: { url: standin.url, entry: import.meta.resolve("pyhdb-rs") } },
    );
    await new Promise((resolve, reject) => worker.once("message", resolve).once("error", reject));
    await worker.terminate();
    await new Promise((resolve) => setTimeout(resolve, 1200));
    assert.deepEqual(await values(await connection.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
  });

  it("declares types that accept the documented options and refuse the others", async () => {
    const require = createRequire(import.meta.url);
    const tsc = join(dirname(require.resolve("typescript/package.json")), "bin", "tsc");
    await run(process.execPath, [tsc, "-p", join(PACKAGE_DIR, "test-types", "tsconfig.json")]).catch(
      (error) => assert.fail(error.stdout || error.message),
    );
  });
});
