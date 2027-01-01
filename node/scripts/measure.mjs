/**
 * Measures the reading of raw chunks from the HANA stand-in: `npm run build` (the release addon),
 * then `node scripts/measure.mjs`.
 *
 * The stand-in is Python and may be the bottleneck of the throughput, so the client CPU time is the
 * figure to compare.
 */
import { connect } from "../dist/index.js";
import { startStandin } from "./standin.mjs";

// Ascending: the peak RSS of a process only grows, so each line shows the peak of its own size.
const SIZES = [100_000, 1_000_000];

const standin = await startStandin();
try {
  await using connection = await connect({ url: standin.url });
  for (const rows of SIZES) {
    const cpuBefore = process.cpuUsage();
    const started = performance.now();
    let bytes = 0;
    for await (const chunk of await connection.query(`SELECT * FROM ROWS_${rows}`)) {
      bytes += chunk.length;
    }
    const seconds = (performance.now() - started) / 1000;
    const cpu = process.cpuUsage(cpuBefore);
    console.log(
      [
        `rows=${rows}`,
        `rows/s=${Math.round(rows / seconds)}`,
        `MB/s=${(bytes / 1e6 / seconds).toFixed(1)}`,
        `cpu_ms=${Math.round((cpu.user + cpu.system) / 1000)}`,
        // maxRSS is in kilobytes.
        `peak_rss_MB=${(process.resourceUsage().maxRSS / 1024).toFixed(1)}`,
      ].join(" "),
    );
  }
} finally {
  standin.stop();
}
