import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { decode, drain, hanaError, open, values } from "./helpers/standin.mjs";

const range = (length) => Array.from({ length }, (_, index) => index);

describe("query", () => {
  it("delivers every row in order as self-contained chunks of at most batchSize rows", async (t) => {
    const { connection } = await open(t, { fetchSize: 7 });
    const chunks = await drain(await connection.query("SELECT * FROM ROWS_100", [], { batchSize: 10 }));
    assert.ok(chunks.every((chunk) => Buffer.isBuffer(chunk)));
    const tables = await decode(chunks);
    assert.ok(tables.every((table) => table.batches.length === 1 && table.numRows <= 10));
    assert.deepEqual(
      tables.flatMap((table) => [...table.getChild("N")]),
      range(100),
    );
  });

  it("gives one schema-only chunk for an empty result", async (t) => {
    const { connection } = await open(t);
    const chunks = await drain(await connection.query("SELECT * FROM ROWS_0"));
    assert.equal(chunks.length, 1);
    const [table] = await decode(chunks);
    assert.equal(table.numRows, 0);
    assert.deepEqual(
      table.schema.fields.map((field) => field.name),
      ["N"],
    );
  });

  it("runs a statement without a result set and yields no chunk", async (t) => {
    const { standin, connection } = await open(t);
    const result = await connection.query("UPDATE T SET A = 1 WHERE B = AFFECT_3");
    assert.deepEqual(await drain(result), []);
    assert.deepEqual(standin.trace(), ["UPDATE T SET A = 1 WHERE B = AFFECT_3"]);
  });

  it("rejects several result sets with ProgrammingError", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("CALL TWOSETS()")),
      hanaError("ProgrammingError"),
    );
  });

  it("rejects a second iteration of a result with ProgrammingError", async (t) => {
    const { connection } = await open(t);
    const result = await connection.query("SELECT * FROM ROWS_3");
    await drain(result);
    await assert.rejects(() => drain(result), hanaError("ProgrammingError"));
  });

  it("rejects with the server code when a fetch fails", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("SELECT FAILFETCH FROM ROWS_100", [], { batchSize: 10 })),
      hanaError(undefined, { serverCode: 4 }),
    );
  });

  it("rejects, and never ends early, when the connection drops mid-result", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("SELECT DROPFETCH FROM ROWS_100", [], { batchSize: 10 })),
      hanaError("OperationalError"),
    );
  });

  for (const sql of ["SELECT V FROM BADDATE", "SELECT V FROM BADDATE_40", "SELECT V FROM TIME2400"]) {
    it(`reports the unrepresentable value of ${sql} as DataError and keeps working`, async (t) => {
      const { connection } = await open(t);
      await assert.rejects(async () => drain(await connection.query(sql)), hanaError("DataError"));
      assert.deepEqual(await values(await connection.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
    });
  }

  it("rejects a LOB above maxLobBytes instead of truncating it", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("SELECT * FROM HUGELOB", [], { maxLobBytes: 1000 })),
      hanaError("DataError"),
    );
  });

  it("rejects a floating DECIMAL without a scale, naming the column and the option", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("SELECT * FROM FLOATDEC")),
      hanaError("ProgrammingError", { message: /(?=.*AMOUNT)(?=.*floatingDecimalScale)/s }),
    );
  });

  it("rejects an inexact floating DECIMAL unless rounding is requested", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("SELECT * FROM FLOATDEC", [], { floatingDecimalScale: 1 })),
      hanaError("DataError"),
    );
  });

  it("names the microsecond option for 9999-12-31 and reads it with that unit", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("SELECT * FROM FARDATE")),
      hanaError("DataError", { message: /microsecond/i }),
    );
    const result = await connection.query("SELECT * FROM FARDATE", [], { timestampUnit: "microsecond" });
    const [table] = await decode(await drain(result));
    assert.equal(table.getChild("TS").data[0].values[0], BigInt(Date.UTC(9999, 11, 31)) * 1000n);
  });

  for (const options of [
    { batchsize: 10 },
    { batchSize: 0 },
    { batchSize: -1 },
    { batchSize: 1.5 },
    { maxLobBytes: 0 },
    { floatingDecimalScale: -1 },
    { floatingDecimalScale: 39 },
    { decimalRounding: "up" },
    { timestampUnit: "millisecond" },
  ]) {
    it(`refuses the options ${JSON.stringify(options)} without sending the statement`, async (t) => {
      const { standin, connection } = await open(t);
      await assert.rejects(
        connection.query("SELECT * FROM ROWS_3", [], options),
        (error) => error.name === "HanaError",
      );
      assert.deepEqual(standin.trace(), []);
    });
  }
});
