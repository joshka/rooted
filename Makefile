SHELL := /bin/zsh

.PHONY: backend-fmt backend-test frontend-test frontend-build markdownlint ci dev-backend dev-frontend

backend-fmt:
	cargo fmt --all

backend-test:
	cargo test --workspace

frontend-test:
	cd frontend && npm test

frontend-build:
	cd frontend && npm run build

markdownlint:
	npx markdownlint-cli2 "**/*.md" "#frontend/node_modules"

ci: backend-fmt backend-test frontend-test

dev-backend:
	cargo run --manifest-path backend/Cargo.toml

dev-frontend:
	cd frontend && npm run dev

