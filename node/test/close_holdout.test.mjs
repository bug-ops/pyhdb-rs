import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { describe, it } from "node:test";
import { promisify } from "node:util";
import {
  createPool,
  delay,
  hanaError,
  MESSAGE,
  open,
  PACKAGE_DIR,
  startStandin,
  values,
  waitFor,
  within,
} from "./helpers/standin.mjs";

// The pool reads the schema once per new session, to restore it on reuse (006 FR-005).
const statements = (standin) => standin.trace().filter((sql) => sql !== "SELECT CURRENT_SCHEMA FROM DUMMY");

describe("stopping holdout", () => {
  it("ends a stalled read after readTimeoutMs", async (t) => {
    const { connection } = await open(t, { readTimeoutMs: 500 });
    await assert.rejects(
      within(5000, connection.execute("UPDATE T SET A = SLEEP_30000")),
      hanaError("OperationalError"),
    );
  });

  it("returns a pooled session that finishes within the grace period", async (t) => {
    const standin = await startStandin(t);
    const pool = createPool({ url: standin.url, maxSize: 1 });
    t.after(() => pool.close());
    const connection = await pool.acquire();
    const running = connection.execute("UPDATE T SET A = SLEEP_500");
    await waitFor(() => statements(standin).length === 1);
    await Promise.all([running, connection.close()]);
    const next = await pool.acquire();
    assert.deepEqual(await values(await next.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
    assert.equal(standin.logins(), 1);
    await next.close();
  });

  it("sends no rollback on close after a successful commit", async (t) => {
    const standin = await startStandin(t);
    const pool = createPool({ url: standin.url, maxSize: 1 });
    t.after(() => pool.close());
    const connection = await pool.acquire();
    connection.autocommit = false;
    await connection.execute("INSERT INTO T VALUES (1)");
    await connection.commit();
    await connection.close();
    assert.deepEqual(statements(standin), ["INSERT INTO T VALUES (1)", "COMMIT"]);
  });

  it("rolls back a pooled connection that was collected without close", async (t) => {
    const standin = await startStandin(t);
    const source = `
      import { createPool } from "pyhdb-rs";
      const pool = createPool({ url: ${JSON.stringify(standin.url)}, maxSize: 1 });
      await (async () => {
        const connection = await pool.acquire();
        connection.autocommit = false;
        await connection.execute("INSERT INTO T VALUES (1)");
      })();
      for (let i = 0; i < 100; i += 1) {
        globalThis.gc();
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
      process.exit(0);
    `;
    await promisify(execFile)(process.execPath, ["--expose-gc", "--input-type=module", "-e", source], {
      cwd: PACKAGE_DIR,
    });
    assert.deepEqual(statements(standin), ["INSERT INTO T VALUES (1)", "ROLLBACK"]);
  });

  it("stops the producer when a result is closed", async (t) => {
    const { standin, connection } = await open(t, { fetchSize: 10 });
    const result = await connection.query("SELECT SLOWFETCH FROM ROWS_1000", [], { batchSize: 10 });
    await result[Symbol.asyncIterator]().next();
    await result.close();
    await delay(300);
    const after = standin.requests(MESSAGE.fetch).length;
    await delay(400);
    assert.equal(standin.requests(MESSAGE.fetch).length, after);
  });
});
