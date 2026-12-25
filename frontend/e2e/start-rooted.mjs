import { spawn } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import process from 'node:process';

const frontendDir = process.cwd();
const repoRoot = path.resolve(frontendDir, '..');
const defaultFixtureRoot = path.join(frontendDir, 'e2e', 'fixtures', 'scan-root');
const repoScreenshotRoot = path.join(artifactsDirFor(repoRoot), 'rooted');
const configuredScanRoot = process.env.ROOTED_E2E_SCAN_ROOT
  ? buildScreenshotRoot(repoRoot, repoScreenshotRoot)
  : copyFixture();
const artifactsDir = artifactsDirFor(repoRoot);
const databasePath = path.join(artifactsDir, 'rooted-e2e.db');
const staticDir = path.join(frontendDir, 'dist');

fs.mkdirSync(artifactsDir, { recursive: true });
fs.rmSync(databasePath, { force: true });

process.env.ROOTED_DATABASE_PATH = databasePath;
process.env.ROOTED_SCAN_ROOTS = configuredScanRoot;
// The fixture files are tiny, and by default small files are not listed one by one.
process.env.ROOTED_SMALL_FILE_BYTES = '1';
process.env.ROOTED_STATIC_DIR = staticDir;
process.env.ROOTED_BIND_ADDR = `127.0.0.1:${process.env.ROOTED_E2E_PORT ?? '3000'}`;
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

/** Tests change these files, so they get a copy. */
function copyFixture() {
  const copy = path.join(artifactsDirFor(repoRoot), 'scan-root');
  fs.rmSync(copy, { recursive: true, force: true });
  fs.cpSync(defaultFixtureRoot, copy, { recursive: true });
  return copy;
}

function artifactsDirFor(repoRoot) {
  return path.join(repoRoot, '.artifacts', 'playwright');
}

function buildScreenshotRoot(repoRoot, targetRoot) {
  fs.rmSync(targetRoot, { recursive: true, force: true });
  fs.mkdirSync(targetRoot, { recursive: true });

  const selections = [
    '.github',
    'backend',
    'docs',
    'frontend/src',
    'frontend/package.json',
    'Cargo.toml',
    'README.md',
    'docker-compose.yml',
  ];

  for (const relativePath of selections) {
    const source = path.join(repoRoot, relativePath);
    const destination = path.join(targetRoot, relativePath);
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    fs.cpSync(source, destination, { recursive: true });
  }

  return targetRoot;
}
