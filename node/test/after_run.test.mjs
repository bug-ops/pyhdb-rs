import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { hanaError, open } from "./helpers/standin.mjs";

describe("a refusal of a result that comes after the statement ran", () => {
  for (const [what, sql] of [
    ["several result sets", "CALL TWOSETS()"],
    ["a floating DECIMAL without a scale", "SELECT * FROM FLOATDEC"],
  ]) {
    it(`says so for ${what}`, async (t) => {
      const { standin, connection } = await open(t);
      const message = /^the statement ran, but /;
      await assert.rejects(connection.query(sql), hanaError("ProgrammingError", { message }));
      assert.ok(standin.trace().includes(sql));
    });
  }
});
