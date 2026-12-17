# Performance budget

Reference target (from the original brief): 2 GB RAM / dual-core / HDD
class machine.

- Whole session idle RSS: ≤ 350 MB (Standard), ≤ 220 MB (Minimal set)
- Idle CPU: < 1% across components
- Login to usable desktop: ≤ 10 s
- This rebuild is developed on a shared sandbox (4 cores, ~8 GB RAM) and
  smoke-tested on a 952 MB VPS, so staying inside the budget is a hard
  constraint, not an aspiration. Measured figures are recorded in
  STATUS.md per release.
