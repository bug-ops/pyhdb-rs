/**
 * Loads the native addon built for the running platform.
 */
import { createRequire } from "node:module";
import type * as Addon from "../native/index.js";

export type { NativeConnection, NativePool, QueryResult } from "../native/index.js";

/**
 * The platform parts of the binary names to try, none where there is no binary.
 *
 * Linux tries musl first and lets the loader decide: a glibc system cannot load a musl binary,
 * while musl may load part of a glibc one. Asking the process report instead would need a
 * system permission in Deno.
 */
function targets(): readonly string[] {
  const platform = `${process.platform}-${process.arch}`;
  switch (platform) {
    case "darwin-arm64":
    case "darwin-x64":
      return [platform];
    case "linux-arm64":
    case "linux-x64":
      return [`${platform}-musl`, `${platform}-gnu`];
    case "win32-x64":
      return [`${platform}-msvc`];
    default:
      return [];
  }
}

function load(): typeof Addon {
  const require = createRequire(import.meta.url);
  const causes: unknown[] = [];
  for (const target of targets()) {
    try {
      return require(`../native/pyhdb-rs.${target}.node`) as typeof Addon;
    } catch (cause) {
      causes.push(cause);
    }
  }
  const platform = `${process.platform}-${process.arch}`;
  const reason = causes.length === 0 ? "is not supported" : "has no native binary that can be loaded";
  throw new Error(`pyhdb-rs: ${platform} ${reason}`, { cause: new AggregateError(causes) });
}

export const addon: typeof Addon = load();
