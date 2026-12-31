import { list, queryOptions, text } from "./check.js";
import { awaited, HanaError, settled } from "./errors.js";
import type { NativeConnection } from "./native.js";
import { StreamResult } from "./result.js";
import type { Connection, ParameterValue, QueryOptions, Result } from "./types.js";

/** A {@link Connection} backed by the addon, direct or borrowed from a pool. */
export class SessionConnection implements Connection {
  readonly #native: NativeConnection;

  constructor(native: NativeConnection) {
    this.#native = native;
  }

  get autocommit(): boolean {
    return settled(() => this.#native.autocommit);
  }

  set autocommit(value: boolean) {
    if (typeof value !== "boolean") {
      throw new HanaError("ProgrammingError", "autocommit must be a boolean");
    }
    settled(() => {
      this.#native.autocommit = value;
    });
  }

  async query(sql: string, params?: readonly ParameterValue[], options?: QueryOptions): Promise<Result> {
    const rows = await awaited(() =>
      this.#native.query(text(sql, "sql"), params && list(params, "params"), queryOptions(options)),
    );
    return new StreamResult(rows, this);
  }

  execute(sql: string, params?: readonly ParameterValue[]): Promise<number> {
    return awaited(() => this.#native.execute(text(sql, "sql"), params && list(params, "params")));
  }

  executeBatch(sql: string, rows: readonly (readonly ParameterValue[])[]): Promise<number> {
    return awaited(() =>
      this.#native.executeBatch(
        text(sql, "sql"),
        list(rows, "rows").map((row, index) => list(row, `row ${index + 1}`)),
      ),
    );
  }

  async call(name: string, params?: readonly ParameterValue[], options?: QueryOptions): Promise<Result[]> {
    const results = await awaited(() =>
      this.#native.call(text(name, "name"), params && list(params, "params"), queryOptions(options)),
    );
    return results.map((rows) => new StreamResult(rows, this));
  }

  commit(): Promise<void> {
    return awaited(() => this.#native.commit());
  }

  rollback(): Promise<void> {
    return awaited(() => this.#native.rollback());
  }

  close(): Promise<void> {
    return awaited(() => this.#native.close());
  }

  [Symbol.asyncDispose](): Promise<void> {
    return this.close();
  }
}
