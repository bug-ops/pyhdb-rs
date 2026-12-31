import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { connect } from "pyhdb-rs";
import { createPool, hanaError, startStandin } from "./helpers/standin.mjs";

const closed = hanaError("OperationalError", { message: /^connection is closed$/ });

const CALLS = {
  query: (connection) => connection.query("SELECT * FROM ROWS_3"),
  execute: (connection) => connection.execute("INSERT INTO T VALUES (1)"),
  executeBatch: (connection) => connection.executeBatch("INSERT INTO T VALUES (?)", [[1]]),
  call: (connection) => connection.call("APP.PROC"),
  commit: (connection) => connection.commit(),
  rollback: (connection) => connection.rollback(),
  autocommit: async (connection) => connection.autocommit,
  "autocommit=": async (connection) => {
    connection.autocommit = false;
  },
};

const SOURCES = {
  direct: (_t, url) => connect({ url }),
  pooled: (t, url) => {
    const pool = createPool({ url });
    t.after(() => pool.close());
    return pool.acquire();
  },
};

describe("a call made after close() without awaiting it", () => {
  // Repeated, so that a flag set only by another thread is caught.
  it("finds the connection closed by the time close() returns", async (t) => {
    const standin = await startStandin(t);
    const pool = createPool({ url: standin.url, maxSize: 1 });
    t.after(() => pool.close());
    for (let round = 0; round < 500; round++) {
      const connection = await pool.acquire();
      const closing = connection.close();
      assert.throws(() => connection.autocommit, closed);
      await closing;
    }
  });

  for (const [source, open] of Object.entries(SOURCES)) {
    for (const [name, call] of Object.entries(CALLS)) {
      it(`${name} on a ${source} connection is refused and reaches no server`, async (t) => {
        const standin = await startStandin(t);
        const connection = await open(t, standin.url);
        const before = standin.trace();
        const closing = connection.close();
        const refused = assert.rejects(call(connection), closed);
        await Promise.all([closing, refused]);
        assert.deepEqual(standin.trace(), before);
      });
    }
  }
});
