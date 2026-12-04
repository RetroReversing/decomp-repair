"""Generators for phase_donor_repairs (tests/module_diff.py): the module's own two-phase clamp source mutated."""
from modgen.common import mutate, test_constants

SOURCE = test_constants("phase_donor_repairs")["SOURCE"]
EDITS = [("+= phase.value;", "+= phase.value + var_a0;"), ("  var_a1 = limit", "  while (arg2) { arg2 -= 1; }\n  var_a1 = limit"),
         ("  var_a1 = limit", "  lbl:\n  var_a1 = limit"), ("  var_a0 >>= 7;\n", ""), ("  var_a0 >>= 7;\n", "  var_a0 = var_a0 >> 7;\n"),
         ("s32 var_a0;", "s32 var_a0;\n  s32 extra;"), ("  s32 var_v1;\n", ""), ("  s32 var_a1;\n", "  u32 var_a1;\n"),
         ("phase.value = ((s32) (var_a1 * arg3)) >> 7;", "phase.value = (var_a1 * arg3) >> 7;"),
         ("phase.value = ((s32) (var_a1 * arg3)) >> 7;", "phase.value = ((int) (var_a1 * arg3)) >> 12;"),
         ("second = (void *) ((arg2 * 2) + base);", "second = (void *) ((arg2 * 2) + (s32) base);"),
         ("second = (void *) ((arg2 * 2) + base);", "second = base;"), ("  register void *second;\n", ""),
         ("  void *base;\n", "  void *base;\n  void *other;\n  other = (void *) (1 + arg2);\n  use(other);\n"),
         ("    s32 value;\n", "    s32 value2;\n"), ("    void *pointer;\n", "    void *ptr;\n"), ("register union", "union"),
         ("phase.pointer = *", "&phase;\n  phase.pointer = *"), ("*((s16 *) (((char *) var_v1) + 0x94)) += var_a0;", "*((s16 *) (((char *) var_v1) + 0x94)) += var_a0 + phase_value;"),
         ("var_v1 = arg2 * 2;", "var_v1 = arg2 * 2;\n  var_a0 = 0;"), ("void f(", "void g(void) {}\nvoid f(")]


def variants(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), "f" if rng.random() < .96 else "g"]


FUNCTIONS = {"phase_donor_repairs.variants": variants}
