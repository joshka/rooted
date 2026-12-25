# Development

## Setup

Install [mise](https://mise.jdx.dev), then run `mise trust && mise install`. That gets Rust, Node
and every other tool. `mise tasks` lists the tasks, which CI also uses.

## Running rooted

Start these in two shells, then open <http://127.0.0.1:5173>:

```bash
mise run dev:backend
mise run dev:frontend
```

The backend scans the current directory by default, and keeps its database in `dev-data`.

## Checks

| Command                  | What it does                                                             |
| ------------------------ | ------------------------------------------------------------------------ |
| `mise run check`         | Everything below except `smoke`                                          |
| `mise run lint`          | Formatting, Clippy, docs, dependencies, spelling, Markdown and workflows |
| `mise run test`          | Backend tests                                                            |
| `mise run frontend:test` | Frontend unit tests                                                      |
| `mise run frontend:e2e`  | Browser tests. Set `ROOTED_E2E_PORT` if port 3000 is in use              |
| `mise run smoke`         | Builds the container image and scans a folder with it                    |
| `mise run fmt`           | Formats Rust and Markdown                                                |

The frontend build fails if the app's JavaScript grows past 100 kB compressed. Draw charts as small
SVGs instead of adding a chart library.

## Scanner Benchmark

Time a scan of a real folder. `benchmark` only walks it, and `benchmark_with_saving` scans it twice
into a temporary database and prints how large that is. The name is a filter, so this runs both:

```bash
ROOTED_BENCH_ROOT=/usr cargo test --release -- --ignored --nocapture benchmark
```

Set `ROOTED_BENCH_CROSS=1` as well to enter other filesystems in `benchmark`. To compare the total
with `du -xs --block-size=1` on Linux, subtract the blocks used by the folders themselves.

`benchmark_tree` needs no folder. It times `/api/tree` on a made-up scan of a million entries:

```bash
cargo test --release -- --ignored --nocapture benchmark_tree
```

`benchmark_search` times searches of a made-up scan of a million entries:

```bash
cargo test --release -- --ignored --nocapture benchmark_search
```

## Tradeoffs and Decisions

- The repository layer is concrete Rust code instead of a generic DAO abstraction because the schema
  is small and tightly bound to the product behavior.
- The UI fetches pages directly from the API without a global store. That keeps data flow visible.
- Playwright-generated screenshots are written under `.artifacts/playwright` and should be uploaded
  to GitHub issues, pull requests, or release assets rather than committed to the repository.
