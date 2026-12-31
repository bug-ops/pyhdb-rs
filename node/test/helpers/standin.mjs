/** Shared helpers of the offline tests: the HANA stand-in of `tests/e2e` and small utilities. */
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { connect, createPool, HanaError } from "pyhdb-rs";

export { connect, createPool, delay, HanaError };

export const E2E_DIR = fileURLToPath(new URL("../../../tests/e2e/", import.meta.url));
export const PACKAGE_DIR = fileURLToPath(new URL("../../", import.meta.url));
export const PYTHON = process.env.PYTHON ?? (process.platform === "win32" ? "python" : "python3");
export const PASSWORD = "s3cretPassw0rd";
export const MESSAGE = { executeDirect: 2, execute: 13, commit: 67, rollback: 68, fetch: 71 };

export function temporaryDirectory(t) {
  const directory = mkdtempSync(join(tmpdir(), "pyhdb-rs-node-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  return directory;
}

/** Start a stand-in that lives as long as the test `t`. */
export async function startStandin(t, { certificates } = {}) {
  const directory = mkdtempSync(join(tmpdir(), "pyhdb-rs-standin-"));
  const logPath = join(directory, "requests.jsonl");
  writeFileSync(logPath, "");
  const args = [join(E2E_DIR, "hana_standin.py"), "--port", "0", "--log", logPath];
  if (certificates) args.push("--tls-cert", certificates.server, "--tls-key", certificates.key);
  const child = spawn(PYTHON, args, { stdio: ["ignore", "pipe", "inherit"] });
  // One hook: Windows cannot remove the open log, and a failed hook skips the ones after it.
  t.after(async () => {
    if (child.pid !== undefined && child.exitCode === null && child.signalCode === null) {
      const exited = once(child, "exit");
      child.kill("SIGKILL");
      await exited;
    }
    rmSync(directory, { recursive: true, force: true, maxRetries: 5 });
  });
  const port = await new Promise((resolve, reject) => {
    createInterface({ input: child.stdout }).once("line", (line) => {
      resolve(Number(line.split(" ")[1]));
    });
    child.once("error", reject);
    child.once("exit", (code) => reject(new Error(`stand-in exited with ${code}`)));
  });
  const text = () => readFileSync(logPath, "utf8");
  const entries = () =>
    text()
      .split(/\r?\n/)
      .filter((line) => line.endsWith("}"))
      .map((line) => JSON.parse(line));
  return {
    port,
    url: `hdbsql://user:${PASSWORD}@127.0.0.1:${port}`,
    text,
    entries,
    requests: (type) => entries().filter((e) => e.type === type),
    executions: () => entries().filter((e) => e.event === "execute"),
    logins: () => entries().filter((e) => e.event === "login").length,
    /** Statements, commits and rollbacks in the order the server received them, upper case. */
    trace: () =>
      entries().flatMap((e) => {
        if (e.event === "execute") return [e.sql.toUpperCase()];
        if (e.type === MESSAGE.executeDirect) return [e.sql.toUpperCase()];
        if (e.type === MESSAGE.commit) return ["COMMIT"];
        if (e.type === MESSAGE.rollback) return ["ROLLBACK"];
        return [];
      }),
  };
}

/** A stand-in and one open connection to it. */
export async function open(t, options = {}) {
  const standin = await startStandin(t);
  const connection = await connect({ url: standin.url, ...options });
  t.after(() => connection.close());
  return { standin, connection };
}

export async function drain(result) {
  const chunks = [];
  for await (const chunk of result) chunks.push(chunk);
  return chunks;
}

/** Each chunk must be readable on its own, so each is decoded separately. */
export async function decode(chunks) {
  const { tableFromIPC } = await import("apache-arrow");
  return chunks.map((chunk) => tableFromIPC(chunk));
}

export async function values(result, column) {
  const tables = await decode(await drain(result));
  return tables.flatMap((table) => [...table.getChild(column)]);
}

/** Predicate for `assert.rejects` / `assert.throws`. */
export function hanaError(code, { serverCode, message } = {}) {
  return (error) => {
    assert.ok(error instanceof HanaError, `not a HanaError: ${error?.stack ?? error}`);
    if (code !== undefined) assert.equal(error.code, code, error.message);
    assert.equal(error.serverCode, serverCode, error.message);
    if (message !== undefined) assert.match(error.message, message);
    return true;
  };
}

/** Fail when `promise` does not settle within `milliseconds`. */
export async function within(milliseconds, promise) {
  const timer = new AbortController();
  const late = delay(milliseconds, undefined, { signal: timer.signal }).then(() => {
    throw new Error(`not settled within ${milliseconds} ms`);
  });
  try {
    return await Promise.race([promise, late]);
  } finally {
    timer.abort();
    late.catch(() => {});
  }
}

export async function waitFor(condition, milliseconds = 10_000) {
  const deadline = Date.now() + milliseconds;
  while (!condition()) {
    assert.ok(Date.now() < deadline, "condition not reached in time");
    await delay(20);
  }
}

/** A CA and a server certificate for 127.0.0.1, issued like `tests/conftest.py` does. */
export function issueCertificates(t) {
  const root = temporaryDirectory(t);
  const path = (name) => join(root, name);
  const openssl = (...args) => execFileSync("openssl", args, { stdio: "pipe" });
  const newKey = ["-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes"];
  mkdirSync(path("trust"));
  writeFileSync(
    path("server.ext"),
    "basicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:localhost,IP:127.0.0.1\n",
  );
  openssl(
    "req",
    "-x509",
    ...newKey,
    "-days",
    "2",
    "-subj",
    "/CN=standin-ca",
    "-addext",
    "keyUsage=critical,keyCertSign",
    "-keyout",
    path("ca.key"),
    "-out",
    path("ca.pem"),
  );
  openssl(
    "req",
    ...newKey,
    "-subj",
    "/CN=localhost",
    "-keyout",
    path("server.key"),
    "-out",
    path("server.csr"),
  );
  openssl(
    "x509",
    "-req",
    "-days",
    "2",
    "-in",
    path("server.csr"),
    "-CA",
    path("ca.pem"),
    "-CAkey",
    path("ca.key"),
    "-CAcreateserial",
    "-extfile",
    path("server.ext"),
    "-out",
    path("server.pem"),
  );
  openssl("x509", "-in", path("ca.pem"), "-outform", "DER", "-out", path("trust/ca.crt"));
  return {
    server: path("server.pem"),
    key: path("server.key"),
    directory: path("trust"),
    pem: readFileSync(path("ca.pem"), "utf8"),
  };
}
