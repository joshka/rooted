# Development

## Prerequisites

- Rust 1.92+
- Node 24+
- npm 11+

## Local Workflow

1. Install frontend dependencies:

```bash
cd frontend
npm install
```

1. Run backend tests:

```bash
cargo test --workspace
```

1. Run frontend tests:

```bash
cd frontend
npm test
```

1. Start the backend:

```bash
cargo run --manifest-path backend/Cargo.toml
```

1. Start the frontend dev server:

```bash
cd frontend
npm run dev
```

## Incremental Implementation Notes

The MVP was built in these phases:

1. repo and app scaffolding
1. SQLite schema and scanner
1. API and merge logic
1. Vue pages for overview, path detail, history, and treemap
1. live progress integration and freshness badges
1. release assets, Docker, and CI

## Tradeoffs and Decisions

- The repository layer is concrete Rust code instead of a generic DAO abstraction because the schema
  is small and tightly bound to the product behavior.
- The UI fetches pages directly from the API without a global store. That keeps data flow visible.
- Scheduled scans are optional and driven by one interval environment variable instead of a job
  subsystem.

## Engineering Guidelines

The design guidance from the implementation brief is captured in
[`docs/engineering-guidelines.md`](/Users/joshka/local/rooted/docs/engineering-guidelines.md) and
the ADR in [`docs/adrs/0001-concept-shaped-code.md`](/Users/joshka/local/rooted/docs/adrs/0001-concept-shaped-code.md).
