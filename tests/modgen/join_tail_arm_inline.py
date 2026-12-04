"""Generators for join_tail_arm_inline (tests/module_diff.py): the module's test sources (a three-way table choice whose join stores
`(value & ~0xFF) | low`, and two such joins in a row) mutated by text edits so the copy and fold fire, fold partly, and decline
(arms that return, stores between a temporary and the copy, reads after the join, volatile accesses, impure or reused values)."""
from . import common

HEAD = '''extern s32 gTable[];
extern s32 D_a;
extern s32 D_b;
extern void *gState;
'''
ONE_SITE = HEAD + '''void f(void *p, s32 i, s32 flag)
{
  void *row;
  s32 value;
  s32 low;
  if (i != 0) {
    row = *(void **)((s8 *)p + 8);
    value = gTable[i];
    low = *(u8 *)((s8 *)gState + 0x30);
  } else {
    if (flag & 1) {
      row = *(void **)((s8 *)p + 8);
      value = D_a;
      low = *(u8 *)((s8 *)row + 0x13);
    } else {
      row = *(void **)((s8 *)p + 8);
      value = D_b;
      low = *(u8 *)((s8 *)row + 0x13);
    }
  }
  *(s32 *)((s8 *)row + 0x10) = (value & ~0xFF) | low;
}
'''
TWO_SITES = HEAD + '''void f(void *p, s32 i, s32 j)
{
  void *row;
  s32 value;
  s32 low;
  if (i != 0) {
    row = *(void **)((s8 *)p + 8);
    value = gTable[i];
    low = *(u8 *)((s8 *)gState + 0x30);
  } else {
    row = *(void **)((s8 *)p + 12);
    value = D_a;
    low = *(u8 *)((s8 *)row + 0x13);
  }
  *(s32 *)((s8 *)row + 0x10) = (value & ~0xFF) | low;
  if (j != 0) {
    row = *(void **)((s8 *)p + 16);
    value = gTable[j];
    low = *(u8 *)((s8 *)gState + 0x31);
  } else {
    row = *(void **)((s8 *)p + 20);
    value = D_b;
    low = *(u8 *)((s8 *)row + 0x14);
  }
  *(s32 *)((s8 *)row + 0x10) = (value & ~0xFF) | low;
}
'''
EDITS = [
    ("void f(", "s32 f("), ("(value & ~0xFF) | low;", "(value & ~0xFF) | low;\n  return value;"), ("(value & ~0xFF) | low;", "(value & ~0xFF) | low;\n  return low;"),
    ("    value = gTable[i];", "    value = gTable[i];\n    *(s32 *)((s8 *)p + 4) = 1;"), ("low = *(u8 *)((s8 *)row + 0x13);", "return;"),
    ("    value = D_a;", "    value = D_a++;"), ("    value = D_a;", "    value = g(D_a);"), ("    value = D_a;", "    value = sizeof(D_a);"), ("value = D_a;", "value = *(volatile s32 *)0xA4500004;"),
    ("(value & ~0xFF) | low;", "(value & ~0xFF) | low;\n  *(volatile s32 *)0xA4500008 = 1;"), ("value = gTable[i];", "value = gTable[i] + value;"),
    ("    low = *(u8 *)((s8 *)gState + 0x30);", "    low = 7;"), ("    low = *(u8 *)((s8 *)gState + 0x30);", "    low = value;"), ("  s32 low;", "  s32 low;\n  s32 extra;"),
    ("  s32 value;", "  s32 value, other;"), ("low;\n}", "low + low;\n}"), ("(value & ~0xFF) | low", "value"), ("(value & ~0xFF) | low", "low = value"),
    ("(value & ~0xFF) | low", "(value & ~0xFF) | (low)"), ("  } else {\n    row", "  } else if (flag) {\n    row = 0;\n    value = 3;\n    low = 4;\n  } else {\n    row"),
    ("  } else {\n    row", "  }\n  else\n  {\n    row"), ("    row = *(void **)((s8 *)p + 8);\n    value", "    row = *(void **)((s8 *)p + 8);\n    low = 1;\n    value"),
    ("    low = *(u8 *)((s8 *)row + 0x14);\n", "    low = *(u8 *)((s8 *)row + 0x14);\n    value = value + 1;\n"), ("  if (j != 0) {", "  if (j != 0)"),
    ("  s32 low;", "  s32 low;\n  s32 *value_ptr;"), ("row", "r"), ("gTable[i]", "gTable[i] /* c */"), ("    low = ", "    low =\n      "), ("  void *row;\n", ""),
]
SEEDS = [ONE_SITE, ONE_SITE, TWO_SITES]


def args(rng):
    src = common.mutate(rng, rng.choice(SEEDS), EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"join_tail_arm_inline.variants": args}
