import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { drain, hanaError, open, values } from "./helpers/standin.mjs";

const EXECUTE_DIRECT = 2;
const PREPARE = 3;

describe("statements holdout", () => {
  it("names the row and the replaced server code of a failed batch", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      connection.executeBatch("INSERT INTO BATCHERR_1X1_E1_C257 VALUES (?)", [[1], [2], [3]]),
      hanaError("ProgrammingError", { serverCode: 257, message: /row 2\b/ }),
    );
  });

  it("carries the server code of a failed procedure call", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(connection.call("FAILPROC"), hanaError("ProgrammingError", { serverCode: 257 }));
  });

  it("prepares again when a procedure with two result sets is called again", async (t) => {
    const { standin, connection } = await open(t);
    const prepares = () =>
      standin.entries().filter((e) => [EXECUTE_DIRECT, PREPARE].includes(e.type) && e.sql.includes("TWOSETS"))
        .length;
    for (const result of await connection.call("TWOSETS")) await drain(result);
    const once = prepares();
    for (const result of await connection.call("TWOSETS")) await drain(result);
    assert.ok(once >= 1);
    assert.equal(prepares(), 2 * once);
  });

  it("reads one of two result sets while the other is never read", async (t) => {
    const { connection } = await open(t);
    const [, second] = await connection.call("TWOSETS");
    assert.deepEqual(await values(second, "ONE"), [1]);
  });
});
