import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { connect, createPool, drain, hanaError, open, startStandin } from "./helpers/standin.mjs";

const notANumber = (name) =>
  hanaError("ProgrammingError", { message: new RegExp(`^${name} must be a number$`) });

describe("numeric options", () => {
  for (const [name, value] of [
    ["fetchSize", null],
    ["readTimeoutMs", "10"],
    ["connectTimeoutMs", true],
  ]) {
    it(`names connect's ${name} of the wrong type`, async (t) => {
      const { url } = await startStandin(t);
      await assert.rejects(connect({ url, [name]: value }), notANumber(name));
    });
  }

  for (const name of ["maxSize", "acquireTimeoutMs"]) {
    it(`names the pool's ${name} of the wrong type`, async (t) => {
      const { url } = await startStandin(t);
      assert.throws(() => createPool({ url, [name]: "5" }), notANumber(name));
    });
  }

  for (const name of ["batchSize", "maxLobBytes", "floatingDecimalScale"]) {
    it(`names the query's ${name} of the wrong type`, async (t) => {
      const { connection } = await open(t);
      await assert.rejects(connection.query("SELECT * FROM ROWS_3", [], { [name]: null }), notANumber(name));
    });
  }

  it("serves a result under the largest batch size", async (t) => {
    const { connection } = await open(t);
    const options = { batchSize: Number.MAX_SAFE_INTEGER };
    const chunks = await drain(await connection.query("SELECT * FROM ROWS_3", [], options));
    assert.equal(chunks.length, 1);
  });
});
