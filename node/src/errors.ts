const CODES = [
  "InterfaceError",
  "OperationalError",
  "ProgrammingError",
  "IntegrityError",
  "DataError",
  "NotSupportedError",
  "InternalError",
] as const;

/** The class of a failure, named like the DB-API 2.0 exceptions of the Python binding. */
export type HanaErrorCode = (typeof CODES)[number];

/** The error every method of this package rejects with. */
export class HanaError extends Error {
  override readonly name = "HanaError";
  /** The error class, to branch on without parsing the message. */
  readonly code: HanaErrorCode;
  /** SAP HANA's own error number, set only when the server reported the error. */
  readonly serverCode: number | undefined;

  constructor(code: HanaErrorCode, message: string, serverCode?: number) {
    super(message);
    this.code = code;
    this.serverCode = serverCode;
  }
}

function isCode(value: unknown): value is HanaErrorCode {
  return CODES.some((code) => code === value);
}

/**
 * The error of the addon as a {@link HanaError}. What the addon did not classify, such as an
 * argument of the wrong type, is an `InterfaceError`.
 *
 * @internal
 */
export function toHanaError(error: unknown): HanaError {
  if (error instanceof HanaError) {
    return error;
  }
  if (!(error instanceof Error)) {
    return new HanaError("InterfaceError", String(error));
  }
  const { code, serverCode } = error as { code?: unknown; serverCode?: unknown };
  return new HanaError(
    isCode(code) ? code : "InterfaceError",
    error.message,
    typeof serverCode === "number" ? serverCode : undefined,
  );
}

/**
 * Runs `call` at once, so that the addon copies the arguments before the caller goes on.
 *
 * @internal
 */
export function settled<T>(call: () => T): T {
  try {
    return call();
  } catch (error) {
    throw toHanaError(error);
  }
}

/**
 * Like {@link settled}, for a call that answers with a promise.
 *
 * @internal
 */
export async function awaited<T>(call: () => Promise<T>): Promise<T> {
  try {
    return await call();
  } catch (error) {
    throw toHanaError(error);
  }
}
