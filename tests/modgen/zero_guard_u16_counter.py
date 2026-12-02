"""Generators for zero_guard_u16_counter (tests/module_diff.py): the ray-cast function of tests/test_zero_guard_u16_counter.py, mutated
(guard registers not known zero, stores inside the guard, an else-if guard, comments in the guard, other bounds) so each branch occurs."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("zero_guard_u16_counter")["SOURCE"]
INSIDE = ("            var_s0_2 = 0;\n            if (temp_v1 < ((u16) m->count)) {\n                do {",
          "            if (temp_v1 < ((u16) m->count)) {\n                var_s0_2 = 0;\n                do {")
INSIDE1 = ("            var_s0 = 0;\n            if (flag < ((u16) m->count)) {\n                do {",
           "            if (flag < ((u16) m->count)) {\n                var_s0 = 0;\n                do {")
ELSEIF = ("        } else {\n            var_s0_2 = 0;\n            if (temp_v1 < ((u16) m->count)) {\n                do {",
          "        } else\n            if (temp_v1 < ((u16) m->count)) {\n                var_s0_2 = 0;\n                do {")
EDITS = [INSIDE, INSIDE1, ELSEIF, ("if (temp_v1 != 0) {", "if (o->kind != 0) {"), ("if (temp_v1 != 0) {", "if (temp_v1) {"), ("if (temp_v1 != 0) {", "if ((temp_v1)) {"),
         ("(((s32) flag) == 0)", "(!flag)"), ("(((s32) flag) == 0)", "(flag == 0)"), ("(((s32) flag) == 0) &&", "(((s32) flag) == 0) ||"),
         ("flag < ((u16) m->count)", "flag < m->count"), ("while (((u32) (var_s0 & 0xFFFF)) < ((u16) m->count));", "while (((u32) (var_s0 & 0xFFFF)) < m->count);"),
         ("    s32 var_s0;\n", "    int var_s0;\n"), ("    s32 var_s0;\n", "    register s32 var_s0;\n"), ("    s32 var_s0;\n", ""), ("    s32 var_s0_2;\n", "    unsigned short var_s0_2;\n"),
         ("var_s0_2 = 0;", "var_s0_2 = 1;"), ("var_s0_2 = 0;", "var_s0_2 = 0U;"), ("temp_v1 < ((u16)", "temp_v1 /* z */ < ((u16)"), ("flag < ((u16)", "flag < /* c */ ((u16)"),
         ("var_s0_2 += 1;", "var_s0_2 += 1; var_s0_2 = 0;"), ("do {\n                    if (hit(m, var_s0_2", "do {\n                    if (hit(m, var_s0_2"),
         ("                } while (((u32) (var_s0 & 0xFFFF)) < ((u16) m->count));\n            }\n", "                } while (((u32) (var_s0 & 0xFFFF)) < ((u16) m->count));\n            }\n            foo();\n"),
         ("    return best;", "    while (best);\n    return best;"), ("(u16) m->count", "(u16) m->n"), ("temp_v1 < ((u16) m->count)", "var_s0_2 < ((u16) m->count)"),
         ("        } else {\n            var_s0_2", "        } else if (o) {\n            var_s0_2"), ("& 0xFFFF)) <", "& 0xffff)) <")]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["cast"] * 25 + ["nope"])]


FUNCTIONS = {"zero_guard_u16_counter.variants": args}
