/** Compile-time contracts of the public types: closed choices are unions, not strings. */
import {
  type Connection,
  connect,
  createPool,
  type HanaError,
  type ParameterValue,
  type QueryOptions,
  type TlsOptions,
} from "pyhdb-rs";

export const tls: TlsOptions[] = [
  { mode: "systemRoots" },
  { mode: "certificates", pem: "" },
  { mode: "directory", path: "" },
  { mode: "insecure" },
];

// @ts-expect-error unknown TLS mode
export const badMode: TlsOptions = { mode: "off" };
// @ts-expect-error certificates need their PEM text
export const noPem: TlsOptions = { mode: "certificates" };
// @ts-expect-error unknown rounding
export const badRounding: QueryOptions = { decimalRounding: "up" };
// @ts-expect-error unknown timestamp unit
export const badUnit: QueryOptions = { timestampUnit: "millisecond" };

export const parameters: ParameterValue[] = [null, true, 1, 1n, "", new Uint8Array(), new Date()];
// @ts-expect-error undefined is not a parameter value
export const noValue: ParameterValue = undefined;
// @ts-expect-error objects are not parameter values
export const object: ParameterValue = {};

export function describe(error: HanaError): number | undefined {
  // @ts-expect-error `code` is a closed union of the error classes
  if (error.code === "Arrow") return 0;
  return error.serverCode;
}

export async function use(url: string): Promise<void> {
  await using connection: Connection = await connect({ url, connectTimeoutMs: 1 });
  for await (const chunk of await connection.query("", [1], { batchSize: 1 })) {
    const bytes: Buffer = chunk;
    void bytes;
  }
  const affected: number = await connection.executeBatch("", [[1]]);
  const results = await connection.call("P");
  void affected;
  void results.length;

  const pool = createPool({ url, maxSize: 1 });
  const status: { size: number; available: number; maxSize: number } = pool.status;
  void status;
  // @ts-expect-error a misspelt option must not compile
  await connect({ url, tsl: { mode: "insecure" } });
}
