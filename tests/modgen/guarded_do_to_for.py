"""Generators for guarded_do_to_for (tests/module_diff.py): the module's own test sources (a guarded do-while counted loop, and two
loops with casts and a cast helper), mutated in guard, step, counter set, bound and body so the shapes both fire and fail."""
from . import common

SOURCE = '''void poll(void)
{
  s16 n;
  n = 4;
  if ((s16)n > 0)
  {
    s32 p;
    p = 0;
    do
    {
      step(p);
      mark(p * 2);
      p += 1;
    }
    while (p < (s16)n);
  }
}
'''

TWO = '''inline static u32 widen(s16 arg0)
{
  return (u32) arg0;
}

void fill(s32 *out, s16 *count, s32 n)
{
  s32 i;
  i = 0;
  if (n > 0)
  {
    do
    {
      out[i] = 1;
      i += 1;
    }
    while (i < n);
  }
  if (((s32) (widen((s32) *count) >> 2)) > 0)
  {
    i = 0;
    do
    {
      out[i] = 0;
      i += 1;
    }
    while (i < ((s32) (widen(*count) >> 2)));
  }
}
'''

EDITS = [("(s16)n > 0", "0 < (s16)n"), ("p += 1;", "p++;"), ("p += 1;", "++p;"), ("      mark(p * 2);", "      if (p) continue;"),
         ("p = 0;", "p = 1;"), ("while (p < (s16)n)", "while (p < m)"), ("  }\n}", "  }\n  else\n  {\n    z();\n  }\n}"),
         ("(s16)n > 0", "n != 0"), ("    s32 p;\n", "    s32 p;\n    s32 q;\n"), ("while (p < (s16)n)", "while ((p) < ((s16)n))"),
         ("(s16)n > 0", "(s32)n > 0"), ("p += 1;", "p += 2;"), ("    do\n", "    do /* c */\n"), ("step(p);", "step(p); mark(1);"),
         ("while (p < (s16)n);", "while (p <= (s16)n);"), ("  n = 4;\n", "  n = 4;\n  p = 0;\n"),
         ("if (n > 0)", "if (0 < n)"), ("i += 1;", "i++;"), ("i = 0;\n  if (n > 0)", "if (n > 0)"), ("    i = 0;\n    do", "    do"),
         ("i < n", "i < (s32)n"), ("(u32) arg0", "(u16) arg0"), ("(widen(*count) >> 2)", "(widen(*count) >> 3)"),
         ("((s32) (widen(*count) >> 2))", "(s32) widen(*count)"), ("widen((s32) *count)", "widen(*count"),
         ("i = 0;\n  if (n > 0)", "i = 0;\n  j = 1;\n  if (n > 0)"), ("while (i < n);\n  }", "while (i < n);\n  } else {}")]


def variants(rng):
    r = rng.random()
    src, name = (SOURCE, "poll") if r < .45 else (TWO, "fill") if r < .96 else (common.c_text(rng, 10), "poll")
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, name if rng.random() < .97 else "other"]


FUNCTIONS = {"guarded_do_to_for.variants": variants}
