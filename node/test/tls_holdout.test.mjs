import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { connect, createPool, issueCertificates, startStandin } from "./helpers/standin.mjs";

describe("tls holdout", () => {
  it("lets the URL decide without the tls option", async (t) => {
    const standin = await startStandin(t, { certificates: issueCertificates(t) });
    const url = `${standin.url.replace("hdbsql://", "hdbsqls://")}?insecure_omit_server_certificate_check`;
    await (await connect({ url })).close();
  });

  it("refuses a certificate issued by another CA", async (t) => {
    const standin = await startStandin(t, { certificates: issueCertificates(t) });
    await assert.rejects(
      connect({ url: standin.url, tls: { mode: "certificates", pem: issueCertificates(t).pem } }),
      { name: "HanaError", code: "OperationalError" },
    );
  });

  it("throws at createPool for unusable trust anchors", async (t) => {
    const standin = await startStandin(t);
    assert.throws(
      () => createPool({ url: standin.url, tls: { mode: "certificates", pem: "not a certificate" } }),
      { name: "HanaError" },
    );
    assert.equal(standin.logins(), 0);
  });
});
