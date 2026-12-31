import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { describe, it } from "node:test";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import {
  connect,
  createPool,
  E2E_DIR,
  issueCertificates,
  PACKAGE_DIR,
  PYTHON,
  startStandin,
} from "./helpers/standin.mjs";

const X25519MLKEM768 = 0x11ec;

async function tlsStandin(t) {
  const certificates = issueCertificates(t);
  const standin = await startStandin(t, { certificates });
  const secure = standin.url.replace("hdbsql://", "hdbsqls://");
  return { certificates, plain: standin.url, secure };
}

const works = async (options) => {
  const connection = await connect(options);
  await connection.execute("UPDATE T SET A = 1");
  await connection.close();
};

describe("tls option", () => {
  it("offers the X25519MLKEM768 key share", async () => {
    const client = fileURLToPath(new URL("./helpers/hello.mjs", import.meta.url));
    const script = [
      "import subprocess, sys",
      "sys.path.insert(0, sys.argv[1])",
      "from client_hello import offered_key_shares",
      "run = lambda port: subprocess.run([sys.argv[2], sys.argv[3], str(port)], cwd=sys.argv[4], check=True)",
      "print(offered_key_shares(run))",
    ].join("\n");
    const { stdout } = await promisify(execFile)(PYTHON, [
      "-c",
      script,
      E2E_DIR,
      process.execPath,
      client,
      PACKAGE_DIR,
    ]);
    assert.ok(JSON.parse(stdout).includes(X25519MLKEM768), stdout);
  });

  it("trusts a PEM certificate or a directory, on hdbsqls:// and hdbsql://", async (t) => {
    const { certificates, plain, secure } = await tlsStandin(t);
    const pem = { mode: "certificates", pem: certificates.pem };
    await works({ url: secure, tls: pem });
    await works({ url: plain, tls: pem });
    await works({ url: secure, tls: { mode: "directory", path: certificates.directory } });
    await works({ url: secure, tls: { mode: "insecure" } });
  });

  it("does not trust a private CA with the system roots", async (t) => {
    const { secure } = await tlsStandin(t);
    await assert.rejects(connect({ url: secure, tls: { mode: "systemRoots" } }), {
      name: "HanaError",
      code: "OperationalError",
    });
  });

  it("replaces what the URL says about TLS", async (t) => {
    const { certificates, secure } = await tlsStandin(t);
    const other = issueCertificates(t);
    await assert.rejects(
      connect({
        url: `${secure}?insecure_omit_server_certificate_check`,
        tls: { mode: "certificates", pem: other.pem },
      }),
      { name: "HanaError" },
    );
    await works({
      url: `${secure}?tls_certificate_dir=/nonexistent`,
      tls: { mode: "certificates", pem: certificates.pem },
    });
  });

  it("applies to pooled connections", async (t) => {
    const { certificates, plain } = await tlsStandin(t);
    const pool = createPool({ url: plain, tls: { mode: "certificates", pem: certificates.pem } });
    const connection = await pool.acquire();
    await connection.close();
    await pool.close();
  });

  for (const tls of [{ mode: "off" }, { mode: "certificates" }, { mode: "insecure", extra: 1 }]) {
    it(`refuses ${JSON.stringify(tls)}`, async (t) => {
      const standin = await startStandin(t);
      await assert.rejects(connect({ url: standin.url, tls }), { name: "HanaError" });
      assert.equal(standin.logins(), 0);
    });
  }
});
