"""Generators for reused_temp_split_repairs (tests/module_diff.py): seed functions from the module's tests (a temporary reused in
two places, a goto into the second phase, a switch-arm local, a guard around two phases) mutated by text edits so the splits, the
switch restore and the guarded scope fire and decline."""
from . import common

SPLIT = '''void f(s32 a)
{
  s32 t;

  t = a >> 7;
  g(t);
  t = h() - 1;
  g(t);
}
'''
GOTO = '''
extern void sink(int);
void f(int mode) {
    int counter;
    counter = 0;
    if (mode) goto entered;
    counter = 0;
entered:
    do {
        sink(counter);
        counter++;
    } while (counter < 4);
}
'''
BRANCH = '''
void f(int mode, int input) {
    int value;
    value = 1;
    if (mode) {
        value = input;
        sink(value);
    }
    sink(value);
}
'''
SWITCH = '''void f(s32 which)
{
  s32 value;
  s32 value_b1_;
  switch ((u32)which) {
  case 0:
    value = 0;
    break;
  case 1:
    value_b1_ = h();
    break;
  default:
    value = 2;
    break;
  }
  g(value);
}
'''
GUARD = '''
int f(int *p) {
    int value;
    if (p != 0) {
        value = *p;
        sink(value);
        value = p[1];
        sink(value);
    }
    return 0;
}
'''
SEEDS = [(SPLIT, [
    ("  t = h() - 1;", "  t = t + 1;"), ("  g(t);\n}", "  g(t);\n  t = 5;\n  g(t);\n}"), ("  s32 t;", "  s32 t;\n  s32 t_b1;\n  s32 t_b1_;"),
    ("  g(t);\n  t", "  if (a) goto end;\n  g(t);\n  t"), ("  t = h() - 1;\n  g(t);", "  t = h() - 1;\n  g(t);\nend:"), ("  s32 t;", "  s32 t, u;"),
    ("  s32 t;", "  s32 *t;"), ("  t = a >> 7;", "  t = a >> 7; /* c */"), ("  g(t);\n  t", "  g(t);\n  while (a) { g(t); }\n  t"),
    ("  g(t);\n  t", "  if (a) { t = 2; }\n  g(t);\n  t"), ("t", "q"), ("  g(t);\n}", "  g(t);\n  g(t);\n}"), ("  t = h() - 1;", "  &t;\n  t = h() - 1;"),
    ("  t = a >> 7;", "  t = a >> 7;\n  switch (a) {\n  case 1:\n    t = 3;\n    break;\n  }"),
]), (GOTO, [
    ("    counter = 0;\nentered:", "entered:\n    counter = 0;"), ("    if (mode) goto entered;", "    /* if (mode) goto entered; */"), ("    if (mode) goto entered;", "    if (mode) goto done;"),
    ("    } while (counter < 4);", "    } while (counter < 4);\ndone:"), ("counter = 0;", "counter = 1;"), ("        counter++;", "        counter = counter + 1;"),
]), (BRANCH, [
    ("        value = input;\n        sink(value);", "        value = input;\n        sink(value);\n        value = 3;"), ("    value = 1;", "    value = 1;\n    sink(value);"),
    ("    sink(value);\n}", "    value = 2;\n    sink(value);\n}"), ("    if (mode) {", "    if (mode) {\n        value = 9;"),
    ("    if (mode) {\n        value = input;\n        sink(value);\n    }", "    if (mode) {\n        value = input;\n    } else {\n        value = 0;\n    }"),
]), (SWITCH, [
    ("value_b1_ = h();\n    break;", "value_b1_ = h();\n    g(value_b1_);\n    break;"), ("  g(value);", "  value = h();\n  g(value);"), ("value = 0;", "g(0);"), ("value = 2;", "g(2);"),
    ("s32 value_b1_;", "s16 value_b1_;"), ("value_b1_", "value_b2"), ("value_b1_", "value_b1"), ("  g(value);", "  g(value_b1_);"), ("    break;\n  case 1:", "    break;\n  case 1:\n    case 4:"),
    ("  switch ((u32)which) {", "  value = 5;\n  switch ((u32)which) {"), ("  g(value);", "  value = value + 1;"), ("  default:\n    value = 2;\n    break;", "  default:\n    break;"),
]), (GUARD, [
    ("sink(value);", "break;"), ("sink(value);", "continue;"), ("sink(value);", "MAY_BREAK();"), ("    return 0;", "    else { sink(0); }\n    return 0;"),
    ("        value = *p;", "label: value = *p;"), ("    if (p != 0)", "    goto label;\n    if (p != 0)"), ("        value = p[1];", "        value = M2C_FIELD(p, s32 *, 4);"),
    ("    if (p != 0) {", "    if (p != 0) {\n        sink(1);"), ("    int value;", "    int value;\n    int other;"), ("    return 0;", "    return value;"),
    ("    if (p != 0) {", "    while (p) {"), ("    if (p != 0) {", "    if (p != 0)\n    {"), ("        sink(value);\n        value = p[1];", "        value = p[1];"),
])]


def args(rng):
    seed, edits = rng.choice(SEEDS)
    src = common.mutate(rng, seed, edits, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"reused_temp_split_repairs.variants": args, "reused_temp_split_repairs.guarded_scope_variants": args}
