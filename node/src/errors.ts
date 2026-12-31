/** The class of a failure, named like the DB-API 2.0 exceptions of the Python binding. */
export type HanaErrorCode =
  | "InterfaceError"
  | "OperationalError"
  | "ProgrammingError"
  | "IntegrityError"
  | "DataError"
  | "NotSupportedError"
  | "InternalError";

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
