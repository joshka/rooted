default:
  @just --list

backend-fmt:
  cargo fmt --all

backend-fmt-check:
  cargo fmt --all --check

backend-test:
  cargo test --workspace

frontend-install:
  cd frontend && npm install

frontend-test:
  cd frontend && npm test

frontend-build:
  cd frontend && npm run build

frontend-playwright-install:
  cd frontend && npx playwright install --with-deps chromium

frontend-e2e:
  cd frontend && npm run test:e2e

docker-smoke:
  docker build --tag rooted:smoke .
  scripts/smoke-image.sh rooted:smoke

markdownlint:
  npx markdownlint-cli2

ci: backend-fmt-check frontend-install frontend-test frontend-playwright-install frontend-e2e

dev-backend:
  cargo run --manifest-path backend/Cargo.toml

dev-frontend:
  cd frontend && npm run dev
