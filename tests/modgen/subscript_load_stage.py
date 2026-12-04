"""Generators for subscript_load_stage (tests/module_diff.py): the module's own test source (a load indexing another array inside
loops, with free counters), mutated so locals are missing, used, or addressed, and statements move into braceless bodies."""
import random
from . import common

SOURCE = '''extern s8 T[4][8][34];
void use(s32, s32);

void f(void)
{
  u8 out[8];
  s32 i;
  s32 j;
  s32 k;

  for (i = 0; i < 4; i++) {
    for (j = 0; j < 8; j++) {
      out[j] = T[i][j][T[i][j][0] + 2];
    }
    use(i, 1);
    for (j = 0; j < 8; j++) {
      for (k = 0; k < T[i][j][1]; k++) {
        if (T[i][j][k + 2] == out[j]) { T[i][j][0] = k; break; }
      }
    }
  }
}
'''

EDITS = [("  s32 k;\n", ""), ("k = 0; k <", "i = 0; i <"), ("  s32 k;\n", "  u32 k;\n"), ("  s32 j;\n", "  int j;\n  s32 m;\n"),
         ("use(i, 1);", "k = 3; use(i, k);"), ("use(i, 1);", "use(&k, 1);"), ("      out[j] = T", "      if (i) out[j] = T"),
         ("out[j] = T[i][j][T[i][j][0] + 2];", "out[j] = T[i][j][T[i][j][0] + 2] + T[i][j][T[i][j][0] + 3];"),
         ("T[i][j][0] + 2", "a[b[i]] + 2"), ("out[j] = T", "p->x[T[1]] = T"), ("  s32 i;\n", "  s32 i;\n  s32 __repair_index;\n"),
         ("  s32 k;\n", "  s32 k;\n  unsigned int q;\n"), ("for (j = 0; j < 8; j++) {\n      out", "while (j < 8) {\n      out"),
         ("  s32 j;\n", "  s32 j;\n  s32 *k2;\n"), ("void f(void)\n{", "void f(void)\n#ifdef X\n{"), ("T[i][j][0] + 2", "(T[i][j][0]) + 2"),
         ("T[i][j][0] + 2", "&T[i][j][0] + 2")]
SIMPLE = ["void f(void)\n{\n  s32 i;\n  i = 0;\n  a[i + 1] = b[i];\n}\n",
          "void f(void)\n{\n  s32 i;\n  s32 n;\n  i = 0;\n  n = a[b[i]];\n  if (n)\n    n = c[d[n]];\n  i = a[b[c[i]]];\n}\n"]


def variants(rng):
    src = rng.choice([SOURCE] * 6 + SIMPLE) if rng.random() < .98 else common.c_text(rng, 10)
    src = common.mutate(rng, src, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 12 + ["g"]), rng.choice(["", ""])]


FUNCTIONS = {"subscript_load_stage.variants": variants}
