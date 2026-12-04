"""Generators for walk_reentry_repairs (tests/module_diff.py): the collision sweep of tests/test_walk_reentry_repairs.py, mutated so
each of the four rewrites fires or declines."""
from . import common

CODE = common.test_constants("walk_reentry_repairs")["CODE"]

EDITS = [("var_s3_2", "var_s3_3"), ("u16 var_s4_2;", "s32 var_s4_2;"), ("void *var_s3_2;", "u8 *var_s3_2;"), ("loop_9", "again"),
         ("temp_a2 = tab[1] + (temp_v1_16 * 6);", "temp_a2 = tab[2] + (temp_v1_16 * 3);"), ("if (cell == NULL)", "if (cell == 0)"),
         ("continue;", "break;"), ("if (flag != 0)", "if (flag)"), ("var_s4 & 0xFFFF", "var_s4"), ("goto loop_9;", "goto loop_9; goto loop_9;"),
         ("void *temp_a2;", "u8 *temp_a2;"), ("s32 var_s4;", "s32 var_s4;\n  s32 temp_s4;"), ("cell = cell->next;\n    if", "cell = cell->link;\n    if"),
         ("var_s4_2 = 0;\n      if", "var_s4_2 = 0;\n      foo;\n      if")]


def args(rng):
    src = common.mutate(rng, CODE, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    return [src, rng.choice(["sweep"] * 15 + ["other"])]


FUNCTIONS = {"walk_reentry_repairs.variants": args}
