import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { hanaError, open } from "./helpers/standin.mjs";

describe("call order holdout", () => {
  it("lets a refused call between two valid ones hold no turn", async (t) => {
    const { standin, connection } = await open(t);
    const first = connection.execute("INSERT INTO A VALUES (SLEEP_200)");
    const refused = assert.rejects(
      connection.execute("INSERT INTO B VALUES (?)", [undefined]),
      hanaError(undefined),
    );
    const last = connection.execute("INSERT INTO C VALUES (1)");
    await Promise.all([first, refused, last]);
    assert.deepEqual(standin.trace(), ["INSERT INTO A VALUES (SLEEP_200)", "INSERT INTO C VALUES (1)"]);
  });

  it("goes on after a failed statement in the queue", async (t) => {
    const { standin, connection } = await open(t);
    connection.autocommit = false;
    const failed = assert.rejects(connection.execute("SELECT FAIL_QUERY, SLEEP_200"));
    const rolledBack = connection.rollback();
    await Promise.all([failed, rolledBack]);
    assert.equal(standin.trace().at(-1), "ROLLBACK");
  });
});
