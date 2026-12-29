# Inactive rule proposals

These original rule proposals are retained for review. The shipped rule
directory excludes them because the validator rejects them. Reinstating one
requires a valid, semantically guarded rule and a synthetic regression case.

The first four patterns use nested repetition rejected by the rule engine.
The return-temporary rule lacks the required children specification.

The branch-local field-store rule uses a string for children.each, which
requires an object describing the family and per-site limits.
