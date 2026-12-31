/** SC-001: the types of `SELECT_TYPES` have equal values in both consumer libraries. */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { decode, drain, open } from "./helpers/standin.mjs";

// DATE, TIMESTAMP, SECONDDATE and TIME of the stand-in row, as raw Arrow values.
const DAYS = 19721;
const TIMESTAMP_NS = 1_703_894_400_123_456_600n;
const SECONDDATE_NS = 1_703_894_400_000_000_000n;
const TIME_NS = 3_600_000_000_000n;

async function chunk(t, sql, options) {
  const { connection } = await open(t);
  const chunks = await drain(await connection.query(sql, [], options));
  assert.equal(chunks.length, 1);
  return chunks[0];
}

describe("chunks read by apache-arrow", () => {
  it("hold the exact values of every column type", async (t) => {
    const [table] = await decode([await chunk(t, "SELECT_TYPES FROM DUMMY")]);
    const value = (name) => table.getChild(name).get(0);
    const raw = (name) => table.getChild(name).data[0].values[0];
    assert.deepEqual(
      ["C_TINYINT", "C_SMALLINT", "C_INT", "C_BIGINT", "C_DOUBLE", "C_NVARCHAR", "C_BOOL"].map(value),
      [1, 2, 3, 9_007_199_254_740_993n, 1.5, "héllo", true],
    );
    assert.deepEqual([...value("C_DECIMAL")], [12_345, 0, 0, 0]);
    assert.equal(table.schema.fields.find((field) => field.name === "C_DECIMAL").type.scale, 2);
    assert.deepEqual(["C_DATE", "C_TIMESTAMP", "C_SECONDDATE", "C_TIME"].map(raw), [
      DAYS,
      TIMESTAMP_NS,
      SECONDDATE_NS,
      TIME_NS,
    ]);
    assert.deepEqual([...value("C_VARBINARY")], [1, 2, 255]);
    assert.deepEqual([value("C_NCLOB"), value("C_CLOB")], ["nclob content", "clob content"]);
    assert.equal(Buffer.from(value("C_BLOB")).toString(), "blob-bytes");
    assert.equal(value("C_NULL"), null);
  });
});

describe("chunks read by nodejs-polars", () => {
  it("hold the exact values of every column type", async (t) => {
    const { default: pl } = await import("nodejs-polars");
    const frame = pl.readIPCStream(await chunk(t, "SELECT_TYPES FROM DUMMY"));
    const text = (name) => frame.getColumn(name).cast(pl.Utf8).toArray()[0];
    const raw = (name) => frame.getColumn(name).cast(pl.Int64).cast(pl.Utf8).toArray()[0];
    assert.deepEqual(["C_TINYINT", "C_SMALLINT", "C_INT", "C_BIGINT", "C_DECIMAL", "C_DOUBLE"].map(text), [
      "1",
      "2",
      "3",
      "9007199254740993",
      "123.45",
      "1.5",
    ]);
    assert.deepEqual(["C_NVARCHAR", "C_NCLOB", "C_CLOB", "C_BLOB"].map(text), [
      "héllo",
      "nclob content",
      "clob content",
      "blob-bytes",
    ]);
    assert.deepEqual(["C_BOOL", "C_DATE", "C_TIMESTAMP", "C_SECONDDATE", "C_TIME"].map(raw), [
      "1",
      String(DAYS),
      String(TIMESTAMP_NS),
      String(SECONDDATE_NS),
      String(TIME_NS),
    ]);
    assert.equal(frame.getColumn("C_NULL").nullCount(), 1);
    assert.equal(frame.getColumn("C_VARBINARY").nullCount(), 0);
  });

  it("read a floating DECIMAL at the requested scale, rounded half to even", async (t) => {
    const { default: pl } = await import("nodejs-polars");
    const options = { floatingDecimalScale: 1, decimalRounding: "halfEven" };
    const frame = pl.readIPCStream(await chunk(t, "SELECT * FROM FLOATDEC", options));
    assert.deepEqual(frame.getColumn("AMOUNT").cast(pl.Utf8).toArray(), ["123.4", "0.5", "-7.0", null]);
  });

  it("read the schema-only chunk of an empty result", async (t) => {
    const { default: pl } = await import("nodejs-polars");
    const frame = pl.readIPCStream(await chunk(t, "SELECT * FROM ROWS_0"));
    assert.deepEqual([frame.height, frame.columns], [0, ["N"]]);
  });
});
