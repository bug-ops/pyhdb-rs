/**
 * Checks of what plain JavaScript callers pass: the shape of options and the form of strings.
 * The addon checks the values themselves.
 */
import { HanaError } from "./errors.js";
import type { ConnectOptions, PoolOptions, QueryOptions, TlsOptions } from "./types.js";

/** The keys of a type, each required to appear, so that the list cannot fall behind. */
type Keys<T> = Readonly<Record<keyof T, true>>;

/** The keys of a type that hold a number. */
type Numbers<T> = { [Key in keyof T]-?: NonNullable<T[Key]> extends number ? Key : never }[keyof T];

const CONNECT_KEYS: Keys<ConnectOptions> = {
  url: true,
  tls: true,
  fetchSize: true,
  readTimeoutMs: true,
  connectTimeoutMs: true,
};

const POOL_KEYS: Keys<PoolOptions> = {
  url: true,
  tls: true,
  fetchSize: true,
  readTimeoutMs: true,
  maxSize: true,
  acquireTimeoutMs: true,
};

const QUERY_KEYS: Keys<QueryOptions> = {
  batchSize: true,
  maxLobBytes: true,
  floatingDecimalScale: true,
  decimalRounding: true,
  timestampUnit: true,
};

const CONNECT_NUMBERS: Keys<Pick<ConnectOptions, Numbers<ConnectOptions>>> = {
  fetchSize: true,
  readTimeoutMs: true,
  connectTimeoutMs: true,
};

const POOL_NUMBERS: Keys<Pick<PoolOptions, Numbers<PoolOptions>>> = {
  fetchSize: true,
  readTimeoutMs: true,
  maxSize: true,
  acquireTimeoutMs: true,
};

const QUERY_NUMBERS: Keys<Pick<QueryOptions, Numbers<QueryOptions>>> = {
  batchSize: true,
  maxLobBytes: true,
  floatingDecimalScale: true,
};

const TLS_KEYS: { readonly [Mode in TlsOptions["mode"]]: Keys<Extract<TlsOptions, { mode: Mode }>> } = {
  systemRoots: { mode: true },
  certificates: { mode: true, pem: true },
  directory: { mode: true, path: true },
  insecure: { mode: true },
};

function refuse(message: string): never {
  throw new HanaError("ProgrammingError", message);
}

function keys(value: unknown, allowed: object, what: string): asserts value is object {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    refuse(`${what} must be an object`);
  }
  for (const key of Object.keys(value)) {
    if (!Object.hasOwn(allowed, key)) {
      refuse(`unknown ${what} option ${JSON.stringify(key)}`);
    }
  }
}

function oneOf(value: unknown, allowed: readonly string[], name: string): void {
  if (value !== undefined && !allowed.some((choice) => choice === value)) {
    refuse(`${name} must be one of ${allowed.join(", ")}`);
  }
}

/** Refuses a value of another type, which the addon would describe in terms of its own types. */
function numbers(options: object, names: object): void {
  for (const [name, value] of Object.entries(options)) {
    if (Object.hasOwn(names, name) && value !== undefined && typeof value !== "number") {
      refuse(`${name} must be a number`);
    }
  }
}

/** Refuses a string that would reach the server with replacement characters. */
export function text(value: string, name: string): string {
  if (typeof value !== "string") {
    refuse(`${name} must be a string`);
  }
  if (!value.isWellFormed()) {
    throw new HanaError("DataError", `${name} is not well-formed UTF-16`);
  }
  return value;
}

/** The array `value`; the addon reads its elements. */
export function list<T>(value: readonly T[], name: string): T[] {
  if (!Array.isArray(value)) {
    refuse(`${name} must be an array`);
  }
  return value as T[];
}

function tlsOptions(tls: TlsOptions): void {
  const mode: unknown = (tls as { mode?: unknown } | null)?.mode;
  oneOf(mode ?? null, Object.keys(TLS_KEYS), "tls.mode");
  keys(tls, TLS_KEYS[tls.mode], "tls");
  if (tls.mode === "certificates") {
    text(tls.pem, "tls.pem");
  } else if (tls.mode === "directory") {
    text(tls.path, "tls.path");
  }
}

function connectionOptions(options: ConnectOptions | PoolOptions): void {
  text(options.url, "url");
  if (options.tls !== undefined) {
    tlsOptions(options.tls);
  }
}

export function connectOptions(options: ConnectOptions): ConnectOptions {
  keys(options, CONNECT_KEYS, "connect");
  numbers(options, CONNECT_NUMBERS);
  connectionOptions(options);
  return options;
}

export function poolOptions(options: PoolOptions): PoolOptions {
  keys(options, POOL_KEYS, "pool");
  numbers(options, POOL_NUMBERS);
  connectionOptions(options);
  return options;
}

export function queryOptions(options: QueryOptions | undefined): QueryOptions | undefined {
  if (options !== undefined) {
    keys(options, QUERY_KEYS, "query");
    numbers(options, QUERY_NUMBERS);
    oneOf(options.decimalRounding, ["exact", "halfEven"], "decimalRounding");
    oneOf(options.timestampUnit, ["nanosecond", "microsecond"], "timestampUnit");
  }
  return options;
}
