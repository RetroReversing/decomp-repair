"""Generators for guard_symbol_pointer (tests/module_diff.py): the table-decoder sources of tests/test_guard_symbol_pointer.py, mutated."""
from modgen.common import mutate

ASSIGN = '''extern u32 D_800B283C[];
extern u32 D_800B2CB8[];
void f(u32 c)
{
  u32 i;
  u32 k;
  k = 0;
  do {
    if (D_800B283C[k] == c) {
      u32 hb = 1 << c;
      do {
        D_800B2CB8[k] = i | hb;
        i++;
        k++;
      } while (D_800B283C[k] == c);
    }
    c++;
  } while (c < 16);
}
'''
ALIAS = '''extern u32 D_80112EE0[];
void f(u32 *out)
{
  u32 *H;
  u32 c;
  u32 i;
  H = D_80112EE0;
  for (c = 1; c < 16; c++) {
    i = 1;
    if (H[c] != 0) {
      u32 *lim = (u32 *)((char *)H + c * 4);
      do {
        *out++ = c;
        i++;
      } while (*lim >= i);
    }
  }
  for (c = 1; c < 16; c++) {
    i = 1;
    if (H[c] != 0) {
      u32 *lim = (u32 *)((char *)H + c * 4);
      do {
        *out++ = i;
        i++;
      } while (*lim >= i);
    }
  }
}
'''
GUARD = ALIAS.split("  for (c = 1; c < 16; c++) {\n", 2)[1].rsplit("  }\n", 1)[0]
EDITS = [
    ("extern u32 D_800B283C[];\n", ""), ("u32 i;", "volatile u32 i;"), ("extern u32", "extern s16"), ("      u32 hb = 1 << c;\n", ""),
    ("      u32 hb = 1 << c;\n", "      u32 hb = 1 << c;\n      u32 tp;\n"), ("tp", "tp2"), ("while (D_800B283C[k] == c)", "while (D_800B283C[k] == c"),
    ("D_80112EE0", "D_80112EE1"), ("  H = D_80112EE0;\n", "  H = D_80112EE0;\n  H = out;\n"), ("u32 *H;", "u32 *H; u32 *gp;"),
    ("      u32 *lim", "      u32 gp;\n      u32 *lim"), ("(char *)H", "(char *)D_80112EE0"), ("u32 *H;\n", ""), ("D_800B283C[k] == c)", "D_800B2CB8[k] == c)"),
    ("  do {\n    if", "  do {\n    int i2;\n    if"), ("extern u32 D_800B2CB8[];", "extern u32 D_800B2CB8[];\nextern u32 T[5];"),
    ("c++;", "c++; while (D_800B283C[c] == 1) {}"), ("u32 *lim =", "u32 *lim, *lim2 ="),
]


def args(rng):
    src = rng.choice([ASSIGN, ALIAS, ALIAS, ASSIGN])
    if src is ALIAS and rng.random() < .5:
        src = src.replace(GUARD, GUARD * rng.randint(1, 4) if False else GUARD, 1)
        extra = "  for (c = 1; c < 16; c++) {\n" + GUARD + "  }\n"
        src = src.rsplit("}\n", 1)[0] + extra * rng.randint(1, 4) + "}\n"
    header = rng.choice(["", "", "extern u32 D_800B283C[];", "extern u32 D_80112EE0[];\nextern u8 X[3];"])
    src = mutate(rng, src, EDITS, rounds=(0, 1, 1, 2, 3))
    return [src, "f" if rng.random() < .95 else "g", header]


FUNCTIONS = {"guard_symbol_pointer.variants": args}
