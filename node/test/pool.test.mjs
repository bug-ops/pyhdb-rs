import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
  createPool,
  delay,
  hanaError,
  MESSAGE,
  startStandin,
  values,
  waitFor,
  within,
} from "./helpers/standin.mjs";

async function pooled(t, options = {}) {
  const standin = await startStandin(t);
  const pool = createPool({ url: standin.url, maxSize: 1, acquireTimeoutMs: 5000, ...options });
  t.after(() => pool.close());
  return { standin, pool };
}

const rows = async (connection) => values(await connection.query("SELECT * FROM ROWS_3"), "N");

// The pool reads the schema once per new session, to restore it on reuse (006 FR-005).
const statements = (standin) => standin.trace().filter((sql) => sql !== "SELECT CURRENT_SCHEMA FROM DUMMY");

describe("createPool", () => {
  it("does no network I/O", async (t) => {
    const { standin, pool } = await pooled(t);
    await delay(200);
    assert.equal(standin.logins(), 0);
    assert.equal(pool.status.maxSize, 1);
    assert.equal(pool.status.size, 0);
  });

  for (const options of [{ maxSize: 0 }, { maxSize: 1.5 }, { acquireTimeoutMs: 0 }, { maxsize: 1 }]) {
    it(`throws at once for ${JSON.stringify(options)}`, async (t) => {
      const standin = await startStandin(t);
      assert.throws(
        () => createPool({ url: standin.url, ...options }),
        (error) => error.name === "HanaError",
      );
    });
  }
});

describe("Pool", () => {
  it("lends the same session again after close", async (t) => {
    const { standin, pool } = await pooled(t);
    for (let round = 0; round < 3; round += 1) {
      const connection = await pool.acquire();
      assert.deepEqual(await rows(connection), [0, 1, 2]);
      await connection.close();
      await assert.rejects(connection.execute("UPDATE T SET A = 1"), hanaError("OperationalError"));
    }
    assert.equal(standin.logins(), 1);
    assert.deepEqual([pool.status.size, pool.status.available], [1, 1]);
  });

  it("bounds the acquisition by acquireTimeoutMs", async (t) => {
    const { pool } = await pooled(t, { acquireTimeoutMs: 300 });
    const held = await pool.acquire();
    await assert.rejects(within(3000, pool.acquire()), hanaError("OperationalError", { message: /300/ }));
    await held.close();
  });

  it("gives the next borrower autocommit on", async (t) => {
    const { standin, pool } = await pooled(t);
    const first = await pool.acquire();
    first.autocommit = false;
    await first.execute("UPDATE T SET A = 1");
    await first.close();
    const second = await pool.acquire();
    assert.equal(second.autocommit, true);
    await second.execute("UPDATE T SET A = 2");
    const sent = standin.entries().find((e) => e.sql === "UPDATE T SET A = 2");
    assert.equal(sent.autocommit, true);
    await second.close();
  });

  it("rolls back uncommitted work when the connection is closed, not at the next borrow", async (t) => {
    const { standin, pool } = await pooled(t);
    const connection = await pool.acquire();
    connection.autocommit = false;
    await connection.execute("INSERT INTO T VALUES (1)");
    await connection.close();
    assert.deepEqual(statements(standin), ["INSERT INTO T VALUES (1)", "ROLLBACK"]);
  });

  it("refuses new acquisitions after close while lent connections keep working", async (t) => {
    const { pool } = await pooled(t);
    const connection = await pool.acquire();
    await pool.close();
    await assert.rejects(pool.acquire(), hanaError(undefined));
    assert.deepEqual(await rows(connection), [0, 1, 2]);
    await connection.close();
  });

  it("replaces a session whose reset is never answered within the timeout", async (t) => {
    const { pool } = await pooled(t, { acquireTimeoutMs: 1000 });
    const first = await pool.acquire();
    await first.query("SELECT * FROM STALL_RESET");
    await first.close();
    const attempt = pool.acquire().then(
      (connection) => connection.close(),
      (error) => hanaError("OperationalError")(error),
    );
    await within(5000, attempt);
    const next = await pool.acquire();
    assert.deepEqual(await rows(next), [0, 1, 2]);
    await next.close();
  });

  for (const [sql, start] of [
    ["SELECT STALLFETCH FROM ROWS_100", (c, s) => c.query(s).then((r) => r[Symbol.asyncIterator]().next())],
    ["UPDATE T SET A = SLEEP_30000", (c, s) => c.execute(s)],
  ]) {
    it(`lends a working connection after one is closed while stalled on ${sql}`, async (t) => {
      const { standin, pool } = await pooled(t, { maxSize: 2 });
      const connection = await pool.acquire();
      start(connection, sql).catch(() => {});
      const sent = () => (sql.startsWith("SELECT") ? standin.requests(MESSAGE.fetch) : statements(standin));
      await waitFor(() => sent().length === 1);
      await within(8000, connection.close());
      const next = await pool.acquire();
      assert.deepEqual(await rows(next), [0, 1, 2]);
      assert.equal(standin.logins(), 2);
      await next.close();
    });
  }

  it("stops replacing abandoned sessions, so that acquire runs into its timeout", async (t) => {
    const { standin, pool } = await pooled(t, { maxSize: 2, acquireTimeoutMs: 1000 });
    let refusal;
    for (let cycle = 1; cycle <= 5 && refusal === undefined; cycle += 1) {
      const connection = await pool.acquire().catch((error) => {
        refusal = error;
      });
      if (connection === undefined) break;
      const result = await connection.query("SELECT STALLFETCH FROM ROWS_100");
      result[Symbol.asyncIterator]()
        .next()
        .catch(() => {});
      await waitFor(() => standin.requests(MESSAGE.fetch).length === cycle);
      await within(8000, connection.close());
    }
    hanaError("OperationalError")(refusal);
    assert.ok(standin.logins() >= 2 && standin.logins() <= 4, `${standin.logins()} sessions`);
  });

  it("rolls back on close although autocommit was switched on again", async (t) => {
    const { standin, pool } = await pooled(t);
    const connection = await pool.acquire();
    connection.autocommit = false;
    await connection.execute("INSERT INTO T VALUES (1)");
    connection.autocommit = true;
    await connection.close();
    assert.deepEqual(statements(standin), ["INSERT INTO T VALUES (1)", "ROLLBACK"]);
  });

  it("rolls back on close after a failed commit", async (t) => {
    const { standin, pool } = await pooled(t);
    const connection = await pool.acquire();
    connection.autocommit = false;
    await connection.execute("INSERT INTO FAILCOMMIT VALUES (1)");
    connection.autocommit = true;
    await assert.rejects(connection.commit(), hanaError(undefined, { serverCode: 129 }));
    await connection.close();
    assert.deepEqual(statements(standin), ["INSERT INTO FAILCOMMIT VALUES (1)", "COMMIT", "ROLLBACK"]);
  });
});
