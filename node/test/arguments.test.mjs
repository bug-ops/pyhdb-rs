/** What types cannot exclude: Date bounds and the argument types of plain JavaScript callers. */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { hanaError, open } from "./helpers/standin.mjs";

const INSERT = "INSERT INTO T VALUES (?)";

describe("Date bounds", () => {
  for (const instant of ["0000-12-31T23:59:59.999Z", "+010000-01-01T00:00:00.000Z"]) {
    it(`refuses ${instant}`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(
        connection.execute("INSERT INTO TSPARAM VALUES (?)", [new Date(instant)]),
        hanaError("DataError", { message: /0001 to 9999/ }),
      );
      assert.deepEqual(standin.executions(), []);
    });
  }

  it("binds the last millisecond of the year 9999", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO TSPARAM VALUES (?)", [new Date("9999-12-31T23:59:59.999Z")]);
    assert.deepEqual(standin.executions()[0].parameters, ["9999-12-31T23:59:59.999000"]);
  });
});

describe("arguments of another type", () => {
  for (const [name, call] of [
    ["a numeric sql in query", (c) => c.query(1)],
    ["a numeric sql in execute", (c) => c.execute(1)],
    ["a missing sql in executeBatch", (c) => c.executeBatch(undefined, [[1]])],
    ["a numeric procedure name", (c) => c.call(1)],
    ["params that are no array", (c) => c.execute(INSERT, { 0: 1, length: 1 })],
    ["rows that are no array", (c) => c.executeBatch(INSERT, "1")],
    ["a row that is no array", (c) => c.executeBatch(INSERT, [[1], 2])],
    ["null query options", (c) => c.query("SELECT * FROM ROWS_3", [], null)],
    ["query options in an array", (c) => c.query("SELECT * FROM ROWS_3", [], [])],
  ]) {
    it(`refuses ${name} without sending anything`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(call(connection), hanaError("ProgrammingError"));
      assert.deepEqual(standin.trace(), []);
    });
  }

  for (const value of [0, "false", undefined]) {
    it(`refuses ${JSON.stringify(value)} as autocommit and keeps the setting`, async (t) => {
      const { connection } = await open(t);
      assert.throws(() => {
        connection.autocommit = value;
      }, hanaError("ProgrammingError"));
      assert.equal(connection.autocommit, true);
    });
  }
});
