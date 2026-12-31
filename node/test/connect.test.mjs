import assert from "node:assert/strict";
import { createServer } from "node:net";
import { describe, it } from "node:test";
import {
  connect,
  drain,
  hanaError,
  open,
  PASSWORD,
  startStandin,
  values,
  within,
} from "./helpers/standin.mjs";

describe("connect", () => {
  it("returns an open connection with autocommit on", async (t) => {
    const { connection } = await open(t);
    assert.equal(connection.autocommit, true);
    assert.deepEqual(await values(await connection.query("SELECT * FROM ROWS_3"), "N"), [0, 1, 2]);
  });

  it("passes fetchSize to the server requests", async (t) => {
    const { standin, connection } = await open(t, { fetchSize: 17 });
    await drain(await connection.query("SELECT * FROM ROWS_100"));
    assert.ok(standin.requests(71).every((request) => request.fetch_size === 17));
    assert.ok(standin.requests(71).length > 0);
  });

  it("rejects a refused login with the server code and without the password", async (t) => {
    const standin = await startStandin(t);
    const url = `hdbsql://FAILLOGIN:${PASSWORD}@127.0.0.1:${standin.port}`;
    await assert.rejects(connect({ url }), (error) => {
      assert.ok(!`${error.message}\n${error.stack}`.includes(PASSWORD));
      assert.equal(error.serverCode, 10, error.message);
      return true;
    });
  });

  it("rejects with OperationalError when the server does not answer within connectTimeoutMs", async (t) => {
    const sockets = [];
    const server = createServer((socket) => sockets.push(socket));
    await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
    t.after(() => {
      for (const socket of sockets) socket.destroy();
      server.close();
    });
    const url = `hdbsql://user:${PASSWORD}@127.0.0.1:${server.address().port}`;
    await assert.rejects(
      within(5000, connect({ url, connectTimeoutMs: 300 })),
      hanaError("OperationalError"),
    );
  });

  it("rejects a URL of another scheme without echoing the password", async () => {
    await assert.rejects(connect({ url: `postgres://user:${PASSWORD}@127.0.0.1:1` }), (error) => {
      assert.ok(!error.message.includes(PASSWORD), error.message);
      return error.name === "HanaError";
    });
  });

  it("refuses an unknown option key before connecting", async (t) => {
    const standin = await startStandin(t);
    await assert.rejects(connect({ url: standin.url, tsl: { mode: "insecure" } }), /tsl/);
    assert.equal(standin.logins(), 0);
  });

  it("takes readTimeoutMs 0 as no read timeout", async (t) => {
    const { connection } = await open(t, { readTimeoutMs: 0 });
    assert.equal(await connection.execute("UPDATE T SET A = SLEEP_200"), 1);
  });

  for (const [name, options] of Object.entries({
    "fetchSize of 0": { fetchSize: 0 },
    "negative fetchSize": { fetchSize: -1 },
    "connectTimeoutMs of 0": { connectTimeoutMs: 0 },
    "fractional fetchSize": { fetchSize: 1.5 },
    "fetchSize above 32 bits": { fetchSize: 2 ** 32 + 1 },
    "negative readTimeoutMs": { readTimeoutMs: -1 },
    "negative connectTimeoutMs": { connectTimeoutMs: -1 },
  })) {
    it(`refuses a ${name}`, async (t) => {
      const standin = await startStandin(t);
      await assert.rejects(connect({ url: standin.url, ...options }), (error) => error.name === "HanaError");
      assert.equal(standin.logins(), 0);
    });
  }
});
