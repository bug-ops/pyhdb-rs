/**
 * Loads the built package and runs one query against the HANA stand-in, for runtimes that do not
 * run the Node test suite.
 */
import assert from "node:assert/strict";
import { connect } from "../dist/index.js";
import { startStandin } from "./standin.mjs";

const standin = await startStandin();
try {
  await using connection = await connect({ url: standin.url });
  let bytes = 0;
  for await (const chunk of await connection.query("SELECT * FROM ROWS_3")) {
    bytes += chunk.length;
  }
  assert.ok(bytes > 0);
  console.log("ok");
} finally {
  standin.stop();
}
