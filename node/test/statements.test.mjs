import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { decode, delay, hanaError, MESSAGE, open, values } from "./helpers/standin.mjs";

describe("execute", () => {
  it("returns the affected rows, and 0 for DDL", async (t) => {
    const { connection } = await open(t);
    assert.equal(await connection.execute("UPDATE T SET A = 1 WHERE B = AFFECT_3"), 3);
    assert.equal(await connection.execute("CREATE TABLE T (A INT)"), 0);
  });

  it("rejects a result set with ProgrammingError saying that the statement ran", async (t) => {
    const { standin, connection } = await open(t);
    await assert.rejects(
      connection.execute("SELECT * FROM ROWS_3"),
      hanaError("ProgrammingError", { message: /\b(ran|run|executed)\b/i }),
    );
    assert.deepEqual(standin.trace(), ["SELECT * FROM ROWS_3"]);
  });

  it("carries the server code of a failed statement", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      connection.execute("SELECT FAIL_QUERY"),
      hanaError("ProgrammingError", { serverCode: 257, message: /\[257\]/ }),
    );
  });

  it("has no server code when the connection drops", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(connection.execute("UPDATE DROP_CONN SET A = 1"), hanaError("OperationalError"));
  });
});

describe("executeBatch", () => {
  it("returns the total affected rows", async (t) => {
    const { connection } = await open(t);
    assert.equal(await connection.executeBatch("INSERT INTO T VALUES (?)", [[1], [2], [3]]), 3);
  });

  it("sends nothing and returns 0 without rows", async (t) => {
    const { standin, connection } = await open(t);
    assert.equal(await connection.executeBatch("INSERT INTO T VALUES (?)", []), 0);
    assert.deepEqual(standin.trace(), []);
  });

  for (const [name, bad] of [
    ["a wrong length", [1, 2]],
    ["a refused value", [undefined]],
  ]) {
    it(`sends nothing when a row has ${name} and names the row`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(
        connection.executeBatch("INSERT INTO T VALUES (?)", [[1], bad]),
        hanaError(undefined, { message: /row 2\b/ }),
      );
      assert.deepEqual(standin.executions(), []);
    });
  }

  it("names the row and the code of a constraint violation", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      connection.executeBatch("INSERT INTO BATCHERR_1X1_E1 VALUES (?)", [[1], [2], [3]]),
      hanaError("IntegrityError", { serverCode: 301, message: /row 2\b/ }),
    );
  });
});

describe("transactions", () => {
  it("sends statements with autocommit off and then commit or rollback", async (t) => {
    const { standin, connection } = await open(t);
    connection.autocommit = false;
    assert.equal(connection.autocommit, false);
    await connection.execute("INSERT INTO T VALUES (1)");
    await connection.commit();
    await connection.execute("INSERT INTO T VALUES (2)");
    await connection.rollback();
    assert.deepEqual(standin.trace(), [
      "INSERT INTO T VALUES (1)",
      "COMMIT",
      "INSERT INTO T VALUES (2)",
      "ROLLBACK",
    ]);
    assert.ok(
      standin
        .entries()
        .filter((e) => e.sql?.startsWith("INSERT"))
        .every((e) => !e.autocommit),
    );
  });

  it("rejects a failed commit with the server code", async (t) => {
    const { connection } = await open(t);
    connection.autocommit = false;
    await connection.execute("INSERT INTO FAILCOMMIT VALUES (1)");
    await assert.rejects(connection.commit(), hanaError(undefined, { serverCode: 129 }));
  });
});

describe("call", () => {
  it("returns every result set in order, readable in any order", async (t) => {
    const { connection } = await open(t);
    const results = await connection.call("TWOSETS");
    assert.equal(results.length, 2);
    const second = await values(results[1], "ONE");
    const first = await values(results[0], "ONE");
    assert.deepEqual([first, second], [[1], [1]]);
  });

  it("returns an empty array for a procedure without result sets", async (t) => {
    const { connection } = await open(t);
    assert.deepEqual(await connection.call("SYSTEM.FLAG", [true]), []);
  });

  it("fetches nothing for a result that is not iterated, then honours batchSize", async (t) => {
    const { standin, connection } = await open(t, { fetchSize: 100 });
    const [first] = await connection.call("WIDESETS", [], { batchSize: 50 });
    await delay(300);
    assert.equal(standin.requests(MESSAGE.fetch).length, 0);
    const chunk = (await first[Symbol.asyncIterator]().next()).value;
    const [table] = await decode([chunk]);
    assert.equal(table.numRows, 50);
    await first.close();
  });

  it("works on the connection after results that were never read", async (t) => {
    const { connection } = await open(t);
    await connection.call("TWOSETS");
    assert.deepEqual(await values(await connection.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
  });

  for (const name of ["TWOSETS(); DROP TABLE T", "a.b.c", ""]) {
    it(`refuses the name ${JSON.stringify(name)} without sending anything`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(connection.call(name), (error) => error.name === "HanaError");
      assert.deepEqual(standin.trace(), []);
    });
  }
});
