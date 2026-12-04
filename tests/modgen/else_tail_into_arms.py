"""Generators for else_tail_into_arms (tests/module_diff.py): the module's own collision-query source (an if/else whose arms end in
the same call, with a tail), a two-join variant, and mutations that break the arms, add labels, returns and declarations."""
from . import common

SOURCE = """s8 query(f32 *pos, f32 *m, f32 *c, s32 *flags, s32 n, s32 k)
{
  u8 hit;
  s32 i;

  hit = 0;
  for (i = 0; i < n; i++)
  {
    if (k)
    {
      c[0] = 1.0f;
      rotate(m, c);
    }
    else
    {
      c[0] = 2.0f;
      rotate(m, c);
    }
    pos[0] += c[0];
    hit = 1;
    *flags |= k;
  }
  return hit;
}
"""

LOOP = ('  while (n)\n  {\n    if (k)\n    {\n      f(m);\n      rotate(m, c);\n    }\n    else\n    {\n'
        '      rotate(m, c);\n    }\n    g(c);\n    n--;\n  }\n')

EDITS = [("      c[0] = 2.0f;\n      rotate(m, c);", "      rotate(m, c);\n      c[0] = 2.0f;"), ("    hit = 1;\n", "  done:\n    hit = 1;\n"),
         ("    *flags |= k;\n", "    *flags |= k;\n    return hit;\n"), ("    hit = 1;\n", "    s32 q;\n    hit = 1;\n"),
         ("    hit = 1;\n", "    case 1:\n    hit = 1;\n"), ("rotate(m, c);\n    }\n    else", "rotate(m, c, 1);\n    }\n    else"),
         ("    else\n", "    else if (n)\n"), ("    pos[0] += c[0];\n", "    pos[0] += c[0];\n" + "    pos[1] += c[1];\n" * 20),
         ("    pos[0] += c[0];\n    hit = 1;\n    *flags |= k;\n", ""), ("    *flags |= k;\n", "    *flags |= k;\n    if (hit) { k = 0; }\n"),
         ("      rotate(m, c);\n    }\n    else", "      rotate(m, c);\n    } else"), ("  }\n  return hit;", "  }\n  g(c);\n  return hit;"),
         ("    if (k)\n", "    {\n    if (k)\n"), ("      rotate(m, c);\n    }\n    else\n    {", "      rotate(m, c);\n    }\n\n    else\n    {"),
         ("rotate(m, c);\n    }\n    pos", "rotate(m, c);\n    } pos"), ("    hit = 1;\n", "    hit = 1; goto done;\n"), ("    hit = 1;\n", "    s8 hit2[4];\n    hit = 1;\n"),
         ("    pos[0] += c[0];\n", "\tpos[0] += c[0];\n"), ("rotate(m, c);", "rotate(m, c) ;"), ("  hit = 0;\n", "  hit = 0;\n  if (n) { f(); } else { f(); }\n")]


def variants(rng):
    r = rng.random()
    src = SOURCE if r < .5 else SOURCE.replace("  return hit;\n", LOOP + "  return hit;\n") if r < .93 else common.c_text(rng, 10)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, "query" if rng.random() < .97 else "other", ""]


FUNCTIONS = {"else_tail_into_arms.variants": variants}
