"""Generators for spilled_invariant_repairs (tests/module_diff.py): the two sources of tests/test_spilled_invariant_repairs.py, mutated."""
import random

from . import common

CONST = common.test_constants("spilled_invariant_repairs")
SOURCE, MASKS = CONST["SOURCE"], CONST["MASKS"]
LADDER = """void g(int);
void f(int x, int n)
{
  int m;
  int k;
  m = x & 0x10;
  k = x & 4;
  if (x & 0x40) { g(1); }
  if (m) { g(2); }
  if (k) { g(3); }
  if (x & 2) { g(4); }
  if (n > 0) { g(5); }
}
"""

EDITS = [("u8 bytes[3192];", "u8 bytes[100];"), ("u8 bytes[3192];", "u8 bytes[3192];\n    u8 bytes2[4];"), ("pad[3172]", "pad[16]"), ("pad[3180]", "pad[3172]"), ("pad[3180]", "pad[3181]"),
         ("s32 value;\n    } view_spC74;", "f32 value;\n    } view_spC74;"), ("s32 value;\n    } view_spC74;", "u32 value;\n    } view_spC74;"), ("s32 value;\n    } view_spC74;", "s64 value;\n    } view_spC74;"),
         ("fill(&frame.view_sp10.value, i, 0);", "fill(&frame.view_sp10.value, i, 0);\n      fill(&frame.view_spC74.value, 1, 1);"), ("fill(&frame.view_sp10.value, i, 0);", "fill(0, i, 0);"),
         ("b = frame.view_sp24.value;\n      a = frame.view_sp20.value;", "a = frame.view_sp20.value;\n      b = frame.view_sp24.value;"), ("(skip == 0) && (i == frame.view_spC74.value)", "skip == 0 && i == 3"),
         ("(skip == 0) && (i == frame.view_spC74.value)", "(skip == 0) && (i == frame.view_spC74.value) && flags"), ("(skip == 0) && (i == frame.view_spC74.value)", "(skip == 0) || (i == 3)"),
         ("if ((skip == 0)", "if (skip > 0) { a = 2.0f; }\n      if ((skip == 0)"), ("if (flags & 2)", "if (flags & 8)"), ("if (flags & 2)", "if (frame.view_spC7C.value & 1)"), ("if (frame.view_spC7C.value)", "if (flags & 1)"),
         ("      if (flags & 2)\n      {\n        b = a;\n      }\n", "      if (flags & 2)\n      {\n        b = a;\n        a = 0;\n      }\n"), ("      }\n      if (flags & 2)", "      }\n      else { a = 3.0f; }\n      if (flags & 2)"),
         ("*((f32 *) (((char *) p) + 0xC)) = a; p = p + 4;", "*((s16 *) (((char *) p) + 0xC)) = a; p = p + 2;"), ("*((f32 *) (((char *) p) + 0xC)) = a; p = p + 4;", "*((f32 *) (((char *) p) + 0xC)) = a; p = p + 8;"),
         ("*((f32 *) (((char *) p) + 0xC)) = a; p = p + 4;", "*((f32 *) (((char *) p) + 0xE)) = a; p = p + 4;"), ("*((f32 *) (((char *) p) + 0xC)) = a; p = p + 4;", "*((u8 *) (((char *) p) + 010)) = a; p = p + 1;"),
         ("*((f32 *) (((char *) p) + 0xC)) = a; p = p + 4;", "*((u8 *) (((char *) p) + 0x8)) = a; p = p + 1;"), ("      i += 1;\n", "      i += 1;\n      i += 1;\n"), ("      i += 1;\n", "      i = i + 1;\n"),
         ("p = base; }", "p = base; q = 1; }"), ("  void *p;\n", "  void *p;\n  void *q;\n"), ("  void *p;\n", "  char *p;\n"), ("  void *p;\n", ""), ("  void *base;\n", "  void *base;\n  int late_zero;\n"),
         ("  int i;\n", "  int i;\n  int j;\n"), ("  f32 b;\n", "  f32 b;\n  s16 q;\n"), ("n > 0", "n > 0x0"), ("n > 0", "n>0"), ("(n > 0)", "(n > 0) && skip"), ("do { do {", "do {"), ("while (0); p = base; } while (0);", "while (0); p = base; }while(0);"),
         ("f(s32 n, s32 flags, s32 skip)", "f(s32 n, s32 flags, s32 skip, s32 z)"), ("return base;", "if (a > 0) { return 0; }\n  return base;"), ("  union\n", "  int w;\n  union\n"), ("  } frame;\n", "  } frame;\n  int w;\n"),
         ("do { do { frame.view_spC74.value = n - 1; } while (0); p = base; } while (0);", "frame.view_spC74.value = n - 1; p = base;")]
MASK_EDITS = [("0x80", "0x20"), ("0x20))", "0x80))"), ("0x20)", "0x08)"), ("&& (!(b", "&& (!(a"), ("(!(a & 0x80)) && (!(a & 0x20))", "(!(a & 0x80)) && (!(a & 0x20)) && n"), ("(!(a & 0x80)) && (!(a & 0x20))", "((!(a & 0x80)) && (!(a & 0x20)))"),
              ("(n > 0) && (m > 0)", "(n > 0) || (m > 0)"), ("(n > 1) && (m > 1)", "(n > 1) && (m > 1) && (m < 9)"), ("{ g(1); }\n  if", "{ g(1); } else { g(0); }\n  if"), ("g(a);", "g(a); g(a);"), ("b = p[1] >> 23;", "b = a;"), ("0x80", "0x1")]
LADDER_EDITS = [("x & 0x40", "x & 0x10"), ("x & 2", "x & 4"), ("x & 2", "x & 0x01"), ("x & 2", "x & 010"), ("if (m)", "if (m & 1)"), ("{ g(1); }", "{ g(1); g(2); }"), ("{ g(2); }", "{ g(2); } else { g(9); }"),
                ("if (k)", "if ((k))"), ("if (x & 0x40)", "if ( x & 0x40 )"), ("k = x & 4;", "k = x & 0x4;"), ("m = x & 0x10;", "m = x & 0x10;\n  m = x & 0x1;"), ("if (n > 0)", "if (n & 8)"), ("if (x & 2)", "if (0x1 & x)")]


def args(rng: random.Random):
    pick = rng.random()
    if pick < .5:
        src = common.mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    elif pick < .8:
        src = common.mutate(rng, MASKS, MASK_EDITS, rounds=(0, 0, 1, 2))
    else:
        src = common.mutate(rng, LADDER, LADDER_EDITS, rounds=(0, 0, 1, 2))
    return [src, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"spilled_invariant_repairs.variants": args}
