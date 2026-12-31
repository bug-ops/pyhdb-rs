/** Releasing what a caller left behind: unread results, collected results, repeated close. */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { setFlagsFromString } from "node:v8";
import { runInNewContext } from "node:vm";
import {
  createPool,
  delay,
  drain,
  hanaError,
  open,
  startStandin,
  values,
  waitFor,
} from "./helpers/standin.mjs";

const CLOSE_RESULTSET = 69;

setFlagsFromString("--expose-gc");
const collectGarbage = runInNewContext("gc");

describe("unread results of a pooled call", () => {
  it("do not keep the slot after the connection is closed", async (t) => {
    const standin = await startStandin(t);
    const pool = createPool({ url: standin.url, maxSize: 1, acquireTimeoutMs: 2000 });
    t.after(() => pool.close());
    const first = await pool.acquire();
    const results = await first.call("TWOSETS");
    assert.equal(results.length, 2);
    await first.close();

    const next = await pool.acquire();
    assert.deepEqual(await values(await next.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
    assert.equal(standin.logins(), 1);
    for (const result of results) await assert.rejects(drain(result), hanaError("OperationalError"));
    await next.close();
  });
});

describe("a result collected without close", () => {
  it("has its server result set closed", async (t) => {
    const { standin, connection } = await open(t, { fetchSize: 10 });
    const closed = () => standin.requests(CLOSE_RESULTSET).length;
    // Its own scope, so that nothing refers to the result afterwards.
    await (async () => {
      const result = await connection.query("SELECT * FROM ROWS_1000", [], { batchSize: 10 });
      await result[Symbol.asyncIterator]().next();
      await delay(200);
      assert.equal(closed(), 0, "closed while still referenced");
    })();
    await waitFor(() => {
      collectGarbage();
      return closed() === 1;
    });
    assert.deepEqual(await values(await connection.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
  });
});

describe("a second close during the grace period", () => {
  it("resolves only when the running statement has finished", async (t) => {
    const { standin, connection } = await open(t);
    const running = connection.execute("UPDATE T SET A = SLEEP_1000");
    await waitFor(() => standin.trace().length === 1);
    const received = performance.now();
    const first = connection.close();
    await connection.close();
    const elapsed = performance.now() - received;
    assert.ok(elapsed >= 800, `resolved after ${elapsed} ms`);
    assert.equal(await running, 1);
    await first;
  });
});
