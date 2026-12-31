/** Connect over TLS to a listener that records the ClientHello and hangs up. */
import { connect } from "pyhdb-rs";

// `node --test` also loads this file, without a port.
const port = process.argv[2];
if (port === undefined) process.exit(0);
const url = `hdbsqls://user:password@127.0.0.1:${port}?insecure_omit_server_certificate_check`;
await connect({ url }).then(
  () => process.exit(1),
  () => process.exit(0),
);
