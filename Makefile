SHELL := /bin/zsh

.PHONY: backend-fmt backend-test frontend-test frontend-build frontend-e2e markdownlint ci dev-backend dev-frontend

backend-fmt:
	cargo fmt --all

backend-test:
	cargo test --workspace

frontend-test:
	cd frontend && npm test

frontend-build:
	cd frontend && npm run build

frontend-e2e:
	cd frontend && npm run test:e2e

markdownlint:
	npx markdownlint-cli2 "**/*.md" "#frontend/node_modules"

ci: backend-fmt backend-test frontend-test frontend-e2e

dev-backend:
	cargo run --manifest-path backend/Cargo.toml

dev-frontend:
	cd frontend && npm run dev
