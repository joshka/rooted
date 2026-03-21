# ADR 0001: Prefer Concept-Shaped Code

## Status

Accepted

## Context

rooted is intended to stay maintainable as a small OSS project. The implementation brief strongly
prioritized local reasoning, explicit boundaries, concrete code, and high-quality inline
documentation.

## Decision

The project will prefer concept-shaped code:

- cohesive modules that own a real behavior
- concrete implementations before abstraction
- narrow boundaries with visible data flow
- docs that explain purpose, invariants, and edge cases

## Consequences

- Small amounts of duplication are acceptable when they avoid unclear abstractions.
- Utility or helper dumping grounds should be treated as a code smell.
- Traits, generic layers, and broad stores need real pressure before they are introduced.
