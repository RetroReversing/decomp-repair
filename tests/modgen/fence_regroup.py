"""Generators for fence_regroup (tests/module_diff.py): the module's own mixing function (fences, identical-arm guards, a counter
reset before a call) mutated."""
from modgen.common import mutate, test_constants

SOURCE = test_constants("fence_regroup")["SOURCE"]
EDITS = [("  do\n  {\n    prepare();", "  spare = g_done;\n  do\n  {\n    prepare();"),
         ("    prepare();\n", "    prepare();\n    if (g_done)\n    {\n      break;\n    }\n"),
         ("    prepare();\n", "    prepare();\n    if (g_done)\n    {\n      continue;\n    }\n"),
         ("  while (0);\n  finish", "  while (1);\n  finish"), ("if (spare)", "if (spare())"), ("if (spare)", "if (spare = 1)"), ("if (spare)", "if (g_flag)"),
         ("if (count || g_done)", "if (count || helper(g_done))"), ("      count = 0;\n      reset(bound);", "      reset(bound);\n      count = 0;"),
         ("      count = 0;\n      reset(bound);", "      count = 0;\n      reset(count);"), ("  u32 spare;\n", "  u32 spare;\n  u16 flag2;\n"),
         ("extern u16 g_flag;", "extern u16 g_flag;\nextern u16 g_other;"), ("    settle();", "    settle(spare);"),
         ("  if (g_flag != 0)\n  {\n    settle();\n  }\n", "  if (g_flag)\n  {\n    settle();\n  }\n  if (g_done != 0)\n  {\n    settle();\n  }\n"),
         ("      step = 0;\n      value = g_cursor;\n    }\n    else", "      step = 0;\n      value = g_cursor;\n      value = 1;\n    }\n    else"),
         ("    flip = g_cursor ^ 1;\n    pending = g_done;\n", "    flip = g_cursor ^ 1;\n    pending = g_done;\n    flip = 3;\n"),
         ("  u32 index;\n", "  u32 index;\n  u32 flip;\n  u32 pending;\n"), ("mix", "mux"), ("u32 count;", "u32 count;\n  u32 *pc;\n  pc = &count;"),
         ("extern u16 g_done;", "extern volatile u16 g_done;"), ("do\n  {\n    prepare();", "do\n  {\n    do { prepare(); } while (0);"),
         ("  while (0);\n", "  while ( 0 ) ;\n"), ("{\n      do\n      {", "{\n      do { value++; } while (0);\n      do\n      {")]


def variants(rng):
    return [mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3)), "mix" if rng.random() < .96 else "mux"]


FUNCTIONS = {"fence_regroup.variants": variants}
