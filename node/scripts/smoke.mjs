/**
 * Loads the built package and runs one query against the HANA stand-in, for runtimes that do not
 * run the Node test suite.
 */
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { devNull } from "node:os";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { connect } from "../dist/index.js";

const standin = fileURLToPath(new URL("../../tests/e2e/hana_standin.py", import.meta.url));
const python = process.platform === "win32" ? "python" : "python3";
const server = spawn(python, [standin, "--port", "0", "--log", devNull], {
  stdio: ["ignore", "pipe", "inherit"],
});
try {
  const port = await new Promise((resolve, reject) => {
    createInterface({ input: server.stdout }).once("line", (line) => resolve(Number(line.split(" ")[1])));
    server.once("error", reject);
    server.once("exit", (code) => reject(new Error(`stand-in exited with ${code}`)));
  });
  await using connection = await connect({ url: `hdbsql://user:secret@127.0.0.1:${port}` });
  let bytes = 0;
  for await (const chunk of await connection.query("SELECT * FROM ROWS_3")) {
    bytes += chunk.length;
  }
  assert.ok(bytes > 0);
  console.log("ok");
} finally {
  server.kill("SIGKILL");
}
