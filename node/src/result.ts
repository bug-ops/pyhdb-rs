import { awaited, HanaError, settled } from "./errors.js";
import type { QueryResult } from "./native.js";
import type { Connection, Result } from "./types.js";

interface Source {
  readonly rows: QueryResult;
  /** Held so that a connection with unread results is not collected, which would close it. */
  readonly owner: Connection;
}

/** A {@link Result} backed by the addon. */
export class StreamResult implements Result {
  readonly #source: Source;
  #iterated = false;

  constructor(rows: QueryResult, owner: Connection) {
    this.#source = { rows, owner };
  }

  [Symbol.asyncIterator](): AsyncGenerator<Buffer, void, undefined> {
    if (this.#iterated) {
      throw new HanaError("ProgrammingError", "a result can be read only once");
    }
    this.#iterated = true;
    return this.#chunks();
  }

  async close(): Promise<void> {
    settled(() => this.#source.rows.close());
  }

  async *#chunks(): AsyncGenerator<Buffer, void, undefined> {
    const { rows } = this.#source;
    try {
      let chunk = await awaited(() => rows.next());
      while (chunk !== null) {
        yield chunk;
        chunk = await awaited(() => rows.next());
      }
    } finally {
      rows.close();
    }
  }
}
