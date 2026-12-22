// Writes a version's release notes and title from CHANGELOG.md, for the release workflow.
//
//   node scripts/release-notes.mjs <version> <out_dir>
//
// <out_dir>/notes.md gets the version's section without its heading, and <out_dir>/title.txt
// gets "Wayfinder <version>", plus the section's name when its heading has one after "·".
// The files are written here, not printed, so no console code page touches the dashes and
// quotes. With no section for the version, or an empty one, it fails: nothing is published
// without notes.

import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const [version, out] = process.argv.slice(2);
if (!version || !out) {
  console.error("usage: node scripts/release-notes.mjs <version> <out_dir>");
  process.exit(2);
}

const lines = readFileSync(new URL("../CHANGELOG.md", import.meta.url), "utf8").split(/\r?\n/);
// "## 0.7.0 — 2026-12-20 · Web-view apps…": the version, then a space (so 0.7.1 is not 0.7.10).
const start = lines.findIndex((line) => line === `## ${version}` || line.startsWith(`## ${version} `));
if (start < 0) {
  console.error(
    `CHANGELOG.md has no section for ${version}: move Unreleased into "## ${version} — date" before tagging.`,
  );
  process.exit(1);
}
let end = lines.findIndex((line, i) => i > start && line.startsWith("## "));
if (end < 0) end = lines.length;
const notes = lines.slice(start + 1, end).join("\n").trim();
if (!notes) {
  console.error(`The section for ${version} in CHANGELOG.md is empty.`);
  process.exit(1);
}
const name = lines[start].split(" · ").slice(1).join(" · ").trim();

mkdirSync(out, { recursive: true });
writeFileSync(join(out, "notes.md"), `${notes}\n`);
writeFileSync(join(out, "title.txt"), name ? `Wayfinder ${version} · ${name}` : `Wayfinder ${version}`);
console.log(`notes for ${version}: ${notes.split("\n").length} lines`);
