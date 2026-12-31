/**
 * SAP HANA results as Apache Arrow IPC streams.
 *
 * @packageDocumentation
 */
import type { Connection, ConnectOptions, Pool, PoolOptions } from "./types.js";

export { HanaError, type HanaErrorCode } from "./errors.js";
export type {
  Connection,
  ConnectionOptions,
  ConnectOptions,
  ParameterValue,
  Pool,
  PoolOptions,
  PoolStatus,
  QueryOptions,
  Result,
  TlsOptions,
} from "./types.js";

/** Opens one session with autocommit on. */
export async function connect(_options: ConnectOptions): Promise<Connection> {
  throw new Error("not implemented");
}

/** Creates a pool. It does no network I/O; bad options and trust anchors throw here. */
export function createPool(_options: PoolOptions): Pool {
  throw new Error("not implemented");
}
