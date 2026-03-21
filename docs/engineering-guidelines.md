# Engineering Guidelines

This file preserves the code-shape and documentation guidance from the project brief so future
changes can stay consistent with the original maintainability goals.

## Core Principles

- Group code by responsibility, not incidental reuse.
- Keep related behavior together so features are understandable without excessive file-hopping.
- Use one level of abstraction per function when practical.
- Prefer local reasoning over indirection.
- Extract helpers only when they reveal a real concept boundary.
- Keep boundaries narrow and explicit.
- Start with concrete code and let abstractions emerge from real pressure.
- Make data flow and state changes visible.
- Separate responsibilities when that improves clarity.
- Let change patterns guide structure.

## Additional Preferences

- Prefer obvious ownership and concept-based names.
- Avoid abstractions thinner than the code they hide.
- Keep public surfaces smaller than private implementation detail.
- Align seams with real variation, not hypothetical variation.
- Do not over-apply DRY.
- Prefer directness over cleverness.
- Preserve the reader's mental stack.
- Optimize for extension at natural boundaries.
- Keep the whole story visible when the work is linear.

## Documentation Standard

- Treat docs as part of the design.
- Document modules, types, functions, and important private helpers.
- Explain purpose, invariants, assumptions, edge cases, and relationships.
- Avoid docs that merely restate names or signatures.

## Language-Specific Notes

- In Rust, prefer concrete structs and enums before traits.
- In TypeScript, keep domain logic visible and avoid giant utility modules or broad global stores.
- In both languages, prefer concept-shaped modules over taxonomy-by-folder for its own sake.

See the ADR in
[`docs/adrs/0001-concept-shaped-code.md`](/Users/joshka/local/rooted/docs/adrs/0001-concept-shaped-code.md)
for the preserved rationale.
