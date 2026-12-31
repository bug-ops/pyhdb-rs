/**
 * What the server certificate is verified against. It replaces everything the URL says about TLS.
 */
export type TlsOptions =
  | { readonly mode: "systemRoots" }
  | { readonly mode: "certificates"; readonly pem: string }
  | { readonly mode: "directory"; readonly path: string }
  | { readonly mode: "insecure" };

/** The settings shared by direct and pooled connections. */
export interface ConnectionOptions {
  /** A `hdbsql://` or `hdbsqls://` URL with credentials. */
  readonly url: string;
  /** How the server is verified; without it the URL decides. */
  readonly tls?: TlsOptions;
  /** Rows per fetch from the server. */
  readonly fetchSize?: number;
  /** Time limit of one server answer; unset or 0 means none. */
  readonly readTimeoutMs?: number;
}

/** The settings of {@link connect}. */
export interface ConnectOptions extends ConnectionOptions {
  /** Time limit of the whole connection attempt, 30000 by default. */
  readonly connectTimeoutMs?: number;
}

/** The settings of {@link createPool}. */
export interface PoolOptions extends ConnectionOptions {
  /** Largest number of lent and idle connections, 10 by default. */
  readonly maxSize?: number;
  /** Time limit of one acquisition, connecting included, 30000 by default. */
  readonly acquireTimeoutMs?: number;
}

/** How the rows of a result become Arrow data. */
export interface QueryOptions {
  /** Largest number of rows per chunk, 65536 by default. */
  readonly batchSize?: number;
  /** A larger LOB fails the read instead of being truncated. */
  readonly maxLobBytes?: number;
  /** Scale of the columns whose DECIMAL has no fixed one; without it such a column is refused. */
  readonly floatingDecimalScale?: number;
  /** What happens to digits beyond the scale, `"exact"` by default. */
  readonly decimalRounding?: "exact" | "halfEven";
  /** Unit of the timestamp columns, `"nanosecond"` by default. */
  readonly timestampUnit?: "nanosecond" | "microsecond";
}

/** A value bound to a `?`. A `Date` binds as UTC and is refused where the column would cut it off. */
export type ParameterValue = null | boolean | number | bigint | string | Uint8Array | Date;

/**
 * The rows of one result set, read once.
 *
 * Each chunk is a complete Arrow IPC stream with at most one record batch; an empty result gives one
 * chunk that holds only the schema. A failure rejects the iteration, which never ends normally then.
 */
export interface Result extends AsyncIterable<Buffer> {
  /** Stops reading without waiting for the server; later reads reject. */
  close(): Promise<void>;
}

/** One database session. Calls run on the server in the order they were made. */
export interface Connection extends AsyncDisposable {
  /** Whether each statement commits by itself; an assignment applies to later calls only. */
  autocommit: boolean;
  /** Runs a statement and streams its result set. */
  query(sql: string, params?: readonly ParameterValue[], options?: QueryOptions): Promise<Result>;
  /** Runs a statement without a result set and returns the number of affected rows. */
  execute(sql: string, params?: readonly ParameterValue[]): Promise<number>;
  /** Runs a statement once per row and returns the total number of affected rows. */
  executeBatch(sql: string, rows: readonly (readonly ParameterValue[])[]): Promise<number>;
  /** Calls a procedure with IN parameters and returns its result sets in server order. */
  call(name: string, params?: readonly ParameterValue[], options?: QueryOptions): Promise<Result[]>;
  /** Commits the current transaction, after the calls made before this one. */
  commit(): Promise<void>;
  /** Rolls the current transaction back, after the calls made before this one. */
  rollback(): Promise<void>;
  /** Closes the session, or returns it to its pool; uncommitted work is not kept. */
  close(): Promise<void>;
}

/** Occupancy of a {@link Pool}. */
export interface PoolStatus {
  /** Sessions the pool holds now, lent and idle. */
  readonly size: number;
  /** Idle sessions ready to be lent. */
  readonly available: number;
  /** The configured largest number of sessions. */
  readonly maxSize: number;
}

/** Sessions kept open for reuse. */
export interface Pool {
  /** The occupancy at the moment of reading. */
  readonly status: PoolStatus;
  /** Lends a session with autocommit on; `close()` on it returns it. */
  acquire(): Promise<Connection>;
  /** Refuses new acquisitions and drops idle sessions; lent ones work until closed. */
  close(): Promise<void>;
}
