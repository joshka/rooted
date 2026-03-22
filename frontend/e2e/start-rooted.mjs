import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const frontendDir = process.cwd();
const repoRoot = path.resolve(frontendDir, '..');
const fixtureRoot = path.join(frontendDir, 'e2e', 'fixtures', 'scan-root');
const artifactsDir = path.join(repoRoot, '.artifacts', 'playwright');
const databasePath = path.join(artifactsDir, 'rooted-e2e.db');
const staticDir = path.join(frontendDir, 'dist');

fs.mkdirSync(artifactsDir, { recursive: true });
fs.rmSync(databasePath, { force: true });

process.env.ROOTED_DATABASE_PATH = databasePath;
process.env.ROOTED_SCAN_ROOTS = fixtureRoot;
process.env.ROOTED_STATIC_DIR = staticDir;
process.env.ROOTED_BIND_ADDR = '127.0.0.1:3000';
process.env.ROOTED_SCAN_INTERVAL_SECONDS = '';

const child = spawn('cargo', ['run', '--manifest-path', 'backend/Cargo.toml'], {
  cwd: repoRoot,
  stdio: 'inherit',
  env: process.env,
});

child.on('exit', (code, signal) => {
  if (signal) {
    process.kill(process.pid, signal);
    return;
  }
  process.exit(code ?? 1);
});

for (const signal of ['SIGINT', 'SIGTERM']) {
  process.on(signal, () => {
    child.kill(signal);
  });
}
