import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { createPool, startStandin, values } from "./helpers/standin.mjs";

describe("pool holdout", () => {
  it("opens no more than maxSize sessions for concurrent borrowers", async (t) => {
    const standin = await startStandin(t);
    const pool = createPool({ url: standin.url, maxSize: 2 });
    t.after(() => pool.close());
    const work = async () => {
      const connection = await pool.acquire();
      try {
        return await values(await connection.query("SELECT * FROM ROWS_3"), "N");
      } finally {
        await connection.close();
      }
    };
    const results = await Promise.all(Array.from({ length: 6 }, work));
    assert.ok(results.every((rows) => rows.join() === "0,1,2"));
    assert.equal(standin.logins(), 2);
  });

  it("has a maximum of 10 sessions by default", async (t) => {
    const standin = await startStandin(t);
    const pool = createPool({ url: standin.url });
    t.after(() => pool.close());
    assert.equal(pool.status.maxSize, 10);
  });
});
