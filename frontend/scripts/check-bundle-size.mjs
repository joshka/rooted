// Fails the build if the app's JavaScript grows past its budget.
//
// This counts every script, not only those the main screen loads, so splitting the bundle cannot
// hide growth.
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const LIMIT = 100_000;
const assets = fileURLToPath(new URL('../dist/assets/', import.meta.url));

const scripts = fs.readdirSync(assets).filter((name) => name.endsWith('.js'));
const total = scripts.reduce((sum, name) => sum + gzipSync(fs.readFileSync(assets + name)).length, 0);

console.log(`JavaScript: ${(total / 1000).toFixed(1)} kB compressed, limit ${LIMIT / 1000} kB`);
if (scripts.length === 0 || total > LIMIT) {
  console.error(scripts.length === 0 ? 'No scripts found in dist/assets.' : 'Over the limit.');
  process.exit(1);
}
