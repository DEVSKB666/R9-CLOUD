// The next beta after the stable version in package.json:
// 0.1.0 and build 12 give 0.1.1-beta.12, newer than 0.1.0 and older than 0.1.1.
import { readFileSync } from "node:fs";

const [major, minor, patch] = JSON.parse(readFileSync("package.json", "utf8"))
  .version.split("-")[0]
  .split(".")
  .map(Number);
const build = Number(process.argv[2]);
if (!Number.isInteger(build) || build < 1) {
  console.error("usage: node scripts/beta-version.mjs <build number>");
  process.exit(1);
}
console.log(`${major}.${minor}.${patch + 1}-beta.${build}`);
