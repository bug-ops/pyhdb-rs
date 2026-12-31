/** Calls on one connection run in the order they were made. */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { open } from "./helpers/standin.mjs";

describe("call order", () => {
  it("runs an un-awaited commit after the slow statement made before it", async (t) => {
    const { standin, connection } = await open(t);
    connection.autocommit = false;
    await Promise.all([connection.execute("INSERT INTO T VALUES (SLEEP_200)"), connection.commit()]);
    assert.deepEqual(standin.trace(), ["INSERT INTO T VALUES (SLEEP_200)", "COMMIT"]);
  });

  it("applies an autocommit assignment only to later calls", async (t) => {
    const { standin, connection } = await open(t);
    const first = connection.execute("INSERT INTO A VALUES (SLEEP_200)");
    connection.autocommit = false;
    const second = connection.execute("INSERT INTO B VALUES (1)");
    await Promise.all([first, second]);
    const sent = standin.entries().filter((e) => e.sql?.startsWith("INSERT"));
    assert.deepEqual(
      sent.map((e) => [e.sql, e.autocommit]),
      [
        ["INSERT INTO A VALUES (SLEEP_200)", true],
        ["INSERT INTO B VALUES (1)", false],
      ],
    );
  });

  it("copies the arguments when the call is made", async (t) => {
    const { standin, connection } = await open(t);
    const params = [1];
    const bytes = new Uint8Array([1, 2]);
    const rows = [[1]];
    const calls = [
      connection.execute("INSERT INTO T VALUES (SLEEP_200)"),
      connection.execute("INSERT INTO U VALUES (?)", params),
      connection.execute("INSERT INTO BINPARAM VALUES (?)", [bytes]),
      connection.executeBatch("INSERT INTO V VALUES (?)", rows),
    ];
    params[0] = 9;
    bytes[0] = 9;
    rows.push([9]);
    await Promise.all(calls);
    assert.deepEqual(
      standin.executions().map((e) => e.parameters),
      [[1], ["0102"], [1]],
    );
  });
});
