import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { hanaError, open } from "./helpers/standin.mjs";

describe("parameters holdout", () => {
  it("refuses a SECONDDATE with milliseconds in a batch, naming the row", async (t) => {
    const { standin, connection } = await open(t);
    const midnight = new Date("2024-03-13T00:00:00Z");
    await assert.rejects(
      connection.executeBatch("INSERT INTO DATEPARAM VALUES (?, ?)", [
        [midnight, midnight],
        [midnight, new Date("2024-03-13T00:00:00.007Z")],
      ]),
      hanaError("DataError", { message: /row 2\b/ }),
    );
    assert.deepEqual(standin.executions(), []);
  });

  it("holds a Date exactly in a character parameter", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO MIXPARAM VALUES (?)", [new Date("2024-03-13T12:34:56.789Z")]);
    assert.match(standin.executions()[0].parameters[0], /^2024-03-13[T ]12:34:56\.789/);
  });

  it("refuses a negative bigint below 64 bits", async (t) => {
    const { standin, connection } = await open(t);
    await assert.rejects(
      connection.execute("INSERT INTO BIGINTPARAM VALUES (?)", [-(2n ** 63n) - 1n]),
      hanaError(undefined),
    );
    assert.deepEqual(standin.executions(), []);
  });
});
