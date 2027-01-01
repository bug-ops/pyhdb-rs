/** Starts the HANA stand-in of `tests/e2e` for the scripts of this directory. */
import { spawn } from "node:child_process";
import { devNull } from "node:os";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const script = fileURLToPath(new URL("../../tests/e2e/hana_standin.py", import.meta.url));
const python = process.platform === "win32" ? "python" : "python3";

/** The connection URL of a new stand-in, and the function that ends it. */
export async function startStandin() {
  const server = spawn(python, [script, "--port", "0", "--log", devNull], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const stop = () => server.kill("SIGKILL");
  try {
    const port = await new Promise((resolve, reject) => {
      createInterface({ input: server.stdout }).once("line", (line) => resolve(Number(line.split(" ")[1])));
      server.once("error", reject);
      server.once("exit", (code) => reject(new Error(`stand-in exited with ${code}`)));
    });
    return { url: `hdbsql://user:secret@127.0.0.1:${port}`, stop };
  } catch (cause) {
    stop();
    throw cause;
  }
}
