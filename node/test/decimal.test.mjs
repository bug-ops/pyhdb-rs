import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { drain, hanaError, open } from "./helpers/standin.mjs";

const bound = (standin) => standin.executions().map((e) => e.parameters);
const inexact = () => hanaError("DataError", { message: /cannot be stored exactly/ });

// FIXEDPARAM is described as FIXED8 of scale 2; the third placeholder of MIXPARAM is DECIMAL.
const FIXED = "INSERT INTO FIXEDPARAM VALUES (?)";

describe("decimal parameters", () => {
  for (const value of [2.999, "2.999", -0.125, 1e-5, "0.001", 0.1 + 0.2]) {
    it(`refuses ${typeof value} ${value}, which the column would cut off`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(connection.execute(FIXED, [value]), inexact());
      await assert.rejects(connection.query(FIXED, [value]).then(drain), inexact());
      assert.deepEqual(bound(standin), []);
    });
  }

  it("refuses a row of a batch and sends none of it", async (t) => {
    const { standin, connection } = await open(t);
    await assert.rejects(connection.executeBatch(FIXED, [["1.00"], ["19.999"]]), inexact());
    assert.deepEqual(bound(standin), []);
  });

  it("refuses an argument of a procedure", async (t) => {
    const { standin, connection } = await open(t);
    await assert.rejects(connection.call("FIXEDPARAM", ["1.009"]), inexact());
    assert.deepEqual(bound(standin), []);
  });

  it("refuses more digits than a floating DECIMAL holds", async (t) => {
    const { standin, connection } = await open(t);
    const sql = "INSERT INTO MIXPARAM VALUES (?, ?, ?)";
    await assert.rejects(connection.execute(sql, ["a", 1.5, "1234567890".repeat(4)]), inexact());
    assert.deepEqual(bound(standin), []);
  });

  it("accepts every number the column holds exactly", async (t) => {
    const { standin, connection } = await open(t);
    const values = [2.5, "2.50", "12.34000", -0, 100n, "1.5e1", "-0.01"];
    for (const value of values) await connection.execute(FIXED, [value]);
    await connection.execute("INSERT INTO MIXPARAM VALUES (?, ?, ?)", ["a", 1.5, "123456789012.3456789"]);
    assert.equal(bound(standin).length, values.length + 1);
  });
});
