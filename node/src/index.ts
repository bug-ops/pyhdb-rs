/**
 * SAP HANA results as Apache Arrow IPC streams.
 *
 * @packageDocumentation
 */
import { connectOptions, poolOptions } from "./check.js";
import { SessionConnection } from "./connection.js";
import { awaited, settled } from "./errors.js";
import { addon } from "./native.js";
import { SessionPool } from "./pool.js";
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
export async function connect(options: ConnectOptions): Promise<Connection> {
  return new SessionConnection(await awaited(() => addon.connect(connectOptions(options))));
}

/** Creates a pool. It does no network I/O; bad options and trust anchors throw here. */
export function createPool(options: PoolOptions): Pool {
  return new SessionPool(settled(() => addon.createPool(poolOptions(options))));
}
