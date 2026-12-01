"""Generators for dead_scratch_reuse (tests/module_diff.py): the module's own test sources (a commit routine with scratch locals
after a dead one, and a looped variant), mutated so types differ, addresses are taken and later reads appear."""
from . import common

SOURCE = """extern u8 links[];
extern u8 flags[];
s32 commit(s32 first, s32 best)
{
  s32 idx;
  s32 previous;
  s32 next;
  u32 other;
  idx = links[first];
  while (idx != 0xFF)
  {
    best += idx;
    idx = links[idx];
  }
  previous = flags[best];
  if (previous != 0xFF)
  {
    links[previous] = best;
  }
  next = flags[best + 1];
  if (next != 0xFF)
  {
    links[next] = best;
  }
  other = best;
  return other;
}
"""

LOOPED = """extern u8 links[];
extern u8 flags[];
s32 walk(s32 first, s32 best)
{
  s32 idx;
  s32 previous;
  for (;;)
  {
%s    previous = flags[best];
    if (previous == 0) break;
%s  }
  idx = links[first];
  while (idx != 0xFF)
  {
    best += idx;
    idx = links[idx];
  }
  return best;
}
"""

EDITS = [("  other = best;\n  return other;", "  other = best + idx;\n  return other;"), ("  s32 previous;", "  u16 previous;"),
         ("  previous = flags[best];", "  previous = flags[best];\n  use(&previous);"), ("  u32 other;", "  s32 other;"),
         ("  s32 next;", "  s32 next;\n  s32 spare;"), ("links[next] = best;", "links[next] = best; next = 1;"),
         ("  next = flags[best + 1];", "  next = flags[best + 1] + previous;"), ("  idx = links[first];", "  idx = links[first]; idx = idx;"),
         ("  s32 idx;\n", "  s32 idx;\n  s32 idx2;\n"), ("  while (idx", "  if (first) idx = 1;\n  while (idx"),
         ("links[idx];\n  }", "links[idx];\n    other = idx;\n  }"), ("{\n    links[previous]", "{\n    p->previous = 1; links[previous]"),
         ("  s32 previous;", "  s32 previous, other2;"), ("  s32 idx;\n", "  s32 idx;\n  {\n    s32 inner;\n  }\n"), ("flags[best]", "flags[best] == next")]


def variants(rng):
    r = rng.random()
    if r < .55:
        src, name = SOURCE, "commit"
    elif r < .95:
        src = LOOPED % (rng.choice(["", "    idx = 3;\n", "    idx = 3;\n    best += idx;\n", "    best = idx;\n"]),
                        rng.choice(["", "    best += previous;\n", "    previous = 0;\n"]))
        name = "walk"
    else:
        src, name = common.c_text(rng, 12), "commit"
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, name if rng.random() < .96 else "other", ""]


FUNCTIONS = {"dead_scratch_reuse.variants": variants}
