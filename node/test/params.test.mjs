import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { hanaError, open } from "./helpers/standin.mjs";

const bound = (standin) => standin.executions().map((e) => e.parameters);

describe("parameters", () => {
  it("binds safe integers as integers, -0 as 0, and null as null", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO T VALUES (?, ?, ?)", [7, -0, null]);
    assert.deepEqual(bound(standin), [[7, 0, null]]);
  });

  it("binds strings and booleans as they are", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO MIXPARAM VALUES (?, ?, ?, ?)", ["a'; DROP TABLE T", 1.5, 12, true]);
    assert.deepEqual(bound(standin), [["a'; DROP TABLE T", 1.5, "12", true]]);
  });

  it("binds a bigint of 64 bits without losing digits", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO BIGINTPARAM VALUES (?, ?)", [
      9_223_372_036_854_775_807n,
      -(2n ** 63n),
    ]);
    assert.match(standin.text(), /9223372036854775807, -9223372036854775808/);
  });

  it("binds a fraction to a REAL column", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO REALPARAM VALUES (?)", [1.5]);
    assert.deepEqual(bound(standin), [[1.5]]);
  });

  it("binds a Uint8Array as its bytes", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO BINPARAM VALUES (?)", [new Uint8Array([1, 2, 255])]);
    assert.deepEqual(bound(standin), [["0102ff"]]);
  });

  it("binds a Date as UTC to TIMESTAMP", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO TSPARAM VALUES (?)", [new Date("2024-03-13T12:34:56.789Z")]);
    assert.deepEqual(bound(standin), [["2024-03-13T12:34:56.789000"]]);
  });

  it("binds a Date that fits DATE, SECONDDATE and TIMESTAMP exactly", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO DATEPARAM VALUES (?, ?, ?)", [
      new Date("2024-03-13T00:00:00Z"),
      new Date("2024-03-13T12:34:56Z"),
      new Date("2024-03-13T12:34:56.789Z"),
    ]);
    assert.deepEqual(bound(standin), [["2024-03-13", "2024-03-13T12:34:56", "2024-03-13T12:34:56.789000"]]);
  });

  for (const [sql, params, form] of [
    ["INSERT INTO DATEPARAM VALUES (?)", [new Date("2024-03-13T00:00:00.001Z")], /YYYY-MM-DD/],
    [
      "INSERT INTO DATEPARAM VALUES (?, ?)",
      [new Date("2024-03-13T00:00:00Z"), new Date("2024-03-13T12:00:00.500Z")],
      /./,
    ],
    ["INSERT INTO TIMEPARAM VALUES (?)", [new Date("1970-01-01T12:00:00Z")], /HH:MM:SS/],
  ]) {
    it(`refuses a Date that does not fit: ${sql}`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(connection.execute(sql, params), (error) => {
        hanaError("DataError", { message: form })(error);
        assert.ok(!error.message.includes("2024") && !error.message.includes("1970"), error.message);
        return true;
      });
      assert.deepEqual(bound(standin), []);
    });
  }

  it("passes the string form of a date and a time to the server unchanged", async (t) => {
    const { standin, connection } = await open(t);
    await connection.execute("INSERT INTO TIMEPARAM VALUES (?)", ["12:00:00"]);
    assert.deepEqual(bound(standin), [["12:00:00"]]);
  });

  for (const [name, sql, value] of [
    ["undefined", "INSERT INTO T VALUES (?)", undefined],
    ["an invalid Date", "INSERT INTO TSPARAM VALUES (?)", new Date("nonsense")],
    ["a lone surrogate", "INSERT INTO MIXPARAM VALUES (?)", "a\uD800b"],
    ["a bigint above 64 bits", "INSERT INTO BIGINTPARAM VALUES (?)", 2n ** 63n],
    ["a plain object", "INSERT INTO T VALUES (?)", {}],
    ["a fraction for an integer column", "INSERT INTO T VALUES (?)", 1.5],
    ["an unsafe integer for an integer column", "INSERT INTO T VALUES (?)", 2 ** 53],
  ]) {
    it(`refuses ${name} and keeps the connection usable`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(connection.execute(sql, [value]), (error) => {
        hanaError(undefined)(error);
        return true;
      });
      assert.deepEqual(bound(standin), []);
      assert.equal(await connection.execute("UPDATE T SET A = 1"), 1);
    });
  }

  it("refuses a wrong number of values", async (t) => {
    const { standin, connection } = await open(t);
    await assert.rejects(connection.execute("INSERT INTO T VALUES (?, ?)", [1]), hanaError(undefined));
    assert.deepEqual(bound(standin), []);
  });
});
