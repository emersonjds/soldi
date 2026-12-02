// D40/D64: prints the Caddy header line for the page CSP, with every inline <script> of the export hashed.
// Same extraction as `inline_scripts` in crates/soldi-server/src/web.rs. Usage: node scripts/csp-hashes.mjs out
import { createHash } from "node:crypto";
import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const inlineScripts = (html) =>
  html
    .split("<script")
    .slice(1)
    .flatMap((tag) => {
      const attributesEnd = tag.indexOf(">");
      const bodyEnd = tag.indexOf("</script>", attributesEnd);
      if (attributesEnd < 0 || bodyEnd < 0 || tag.slice(0, attributesEnd).includes("src=")) return [];
      return [tag.slice(attributesEnd + 1, bodyEnd)];
    });

const folder = process.argv[2];
const hashes = new Set(
  readdirSync(folder, { recursive: true })
    .filter((file) => file.endsWith(".html"))
    .flatMap((file) => inlineScripts(readFileSync(join(folder, file), "utf8")))
    .map((script) => ` 'sha256-${createHash("sha256").update(script).digest("base64")}'`),
);
const scripts = [...hashes].sort().join("");

console.log(
  `header ?Content-Security-Policy "default-src 'self'; script-src 'self'${scripts}; style-src 'self' 'unsafe-inline'; ` +
    "img-src 'self' data:; font-src 'self'; " +
    "connect-src 'self' https://*.ingest.sentry.io https://*.ingest.us.sentry.io; " +
    "object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'\"",
);
