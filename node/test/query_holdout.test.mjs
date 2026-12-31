import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { decode, delay, drain, hanaError, MESSAGE, open, values } from "./helpers/standin.mjs";

describe("query holdout", () => {
  it("keeps fetching paused while a slow reader holds one of 100 batches", async (t) => {
    const { standin, connection } = await open(t, { fetchSize: 10 });
    const result = await connection.query("SELECT * FROM ROWS_1000", [], { batchSize: 10 });
    const iterator = result[Symbol.asyncIterator]();
    const chunks = [(await iterator.next()).value];
    await delay(500);
    const early = standin.requests(MESSAGE.fetch).length;
    assert.ok(early < 20, `${early} fetches before the reader asked for more`);
    for (let next = await iterator.next(); !next.done; next = await iterator.next()) chunks.push(next.value);
    assert.equal(chunks.length, 100);
    const tables = await decode(chunks);
    assert.deepEqual(
      tables.flatMap((table) => [...table.getChild("N")]),
      Array.from({ length: 1000 }, (_, index) => index),
    );
  });

  it("delivers large objects whole when no limit is set", async (t) => {
    const { connection } = await open(t);
    const [table] = await decode(await drain(await connection.query("SELECT * FROM HUGELOB")));
    assert.equal(table.getChild("C_CLOB").get(0).length, (1 << 20) + 10);
    assert.equal(table.getChild("C_NCLOB").get(0).length, 600_000);
    assert.equal(table.getChild("C_BLOB").get(0).length, (1 << 20) + 10);
  });

  it("keeps the connection usable after a failed fetch", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(async () =>
      drain(await connection.query("SELECT FAILFETCH FROM ROWS_100", [], { batchSize: 10 })),
    );
    assert.deepEqual(await values(await connection.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
  });

  it("reports an unrepresentable TIME from a later fetch as DataError", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      async () => drain(await connection.query("SELECT V FROM BADTIME_40")),
      hanaError("DataError"),
    );
  });

  it("gives a floating DECIMAL the Decimal128(38, scale) type", async (t) => {
    const { connection } = await open(t);
    const result = await connection.query("SELECT * FROM FLOATDEC", [], { floatingDecimalScale: 2 });
    const [table] = await decode(await drain(result));
    const { type } = table.schema.fields[0];
    assert.deepEqual([type.bitWidth, type.precision, type.scale], [128, 38, 2]);
  });

  it("carries the server code of a statement refused at query", async (t) => {
    const { connection } = await open(t);
    await assert.rejects(
      connection.query("SELECT FAIL_SYNTAX42"),
      hanaError("ProgrammingError", { serverCode: 257 }),
    );
  });
});
