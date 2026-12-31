/** Stopping a result or a connection, with the server answering late or never. */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { delay, drain, hanaError, MESSAGE, open, values, waitFor, within } from "./helpers/standin.mjs";

const fetches = (standin) => standin.requests(MESSAGE.fetch).length;

/** A result whose first fetch is never answered, with one read waiting for it. */
async function stalled(connection, standin) {
  const result = await connection.query("SELECT STALLFETCH FROM ROWS_100");
  const pending = result[Symbol.asyncIterator]().next();
  pending.catch(() => {});
  await waitFor(() => fetches(standin) === 1);
  return { result, pending };
}

describe("Result.close", () => {
  it("returns without waiting for a stalled server and can be repeated", async (t) => {
    const { standin, connection } = await open(t);
    const { result } = await stalled(connection, standin);
    await within(1000, result.close());
    await within(1000, result.close());
    await assert.rejects(within(1000, drain(result)), hanaError(undefined));
  });

  it("on early loop exit keeps the same session and stops fetching", async (t) => {
    const { standin, connection } = await open(t, { fetchSize: 10 });
    const result = await connection.query("SELECT SLOWFETCH FROM ROWS_1000", [], { batchSize: 10 });
    for await (const chunk of result) {
      assert.ok(chunk.length > 0);
      break;
    }
    assert.deepEqual(await values(await connection.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
    assert.ok(fetches(standin) < 20, `${fetches(standin)} fetches`);
    assert.equal(standin.logins(), 1);
  });
});

describe("Connection.close", () => {
  it("is idempotent and refuses later calls with OperationalError", async (t) => {
    const { connection } = await open(t);
    await connection.close();
    await connection.close();
    await assert.rejects(connection.query("SELECT * FROM ROWS_3"), hanaError("OperationalError"));
    await assert.rejects(connection.commit(), hanaError("OperationalError"));
  });

  it("is what Symbol.asyncDispose does", async (t) => {
    const { connection } = await open(t);
    await connection[Symbol.asyncDispose]();
    await assert.rejects(connection.execute("UPDATE T SET A = 1"), hanaError("OperationalError"));
  });

  it("makes unread results reject", async (t) => {
    const { connection } = await open(t);
    const result = await connection.query("SELECT * FROM ROWS_100", [], { batchSize: 10 });
    await connection.close();
    await assert.rejects(drain(result), hanaError("OperationalError"));
  });

  it("rejects a pending read at once and settles within the grace period", async (t) => {
    const { standin, connection } = await open(t);
    const { pending } = await stalled(connection, standin);
    const closed = connection.close();
    await assert.rejects(within(2000, pending), hanaError("OperationalError"));
    await within(8000, closed);
  });

  it("lets a statement that finishes within the grace period succeed", async (t) => {
    const { standin, connection } = await open(t);
    const running = connection.execute("UPDATE T SET A = SLEEP_500");
    await waitFor(() => standin.trace().length === 1);
    const closed = connection.close();
    assert.equal(await running, 1);
    await closed;
  });

  it("abandons a stalled statement and never sends the calls behind it", async (t) => {
    const { standin, connection } = await open(t);
    connection.autocommit = false;
    const running = connection.execute("UPDATE T SET A = SLEEP_30000");
    const queued = connection.execute("UPDATE U SET A = 1");
    const commit = connection.commit();
    for (const call of [running, queued, commit]) call.catch(() => {});
    await waitFor(() => standin.trace().length === 1);
    const closed = connection.close();
    await assert.rejects(within(2000, queued), hanaError("OperationalError"));
    await assert.rejects(within(2000, commit), hanaError("OperationalError"));
    await assert.rejects(within(8000, running), hanaError("OperationalError", { message: /unknown/i }));
    await within(8000, closed);
    await delay(100);
    assert.deepEqual(standin.trace(), ["UPDATE T SET A = SLEEP_30000"]);
  });
});
