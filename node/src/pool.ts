import { SessionConnection } from "./connection.js";
import { awaited, settled } from "./errors.js";
import type { NativePool } from "./native.js";
import type { Connection, Pool, PoolStatus } from "./types.js";

/** A {@link Pool} backed by the addon. */
export class SessionPool implements Pool {
  readonly #native: NativePool;

  constructor(native: NativePool) {
    this.#native = native;
  }

  get status(): PoolStatus {
    return settled(() => this.#native.status);
  }

  async acquire(): Promise<Connection> {
    return new SessionConnection(await awaited(() => this.#native.acquire()));
  }

  async close(): Promise<void> {
    settled(() => this.#native.close());
  }
}
