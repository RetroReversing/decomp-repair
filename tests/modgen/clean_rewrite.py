"""Generators for clean_rewrite (tests/module_diff.py): the module's own scaffolded m2c sources (gotos, inline helpers, field views,
phase names, derefs, fences, identical arms) with edits that break each rule's guard."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate, test_constants

C = test_constants("clean_rewrite")
SOURCES = [(C["BACK_LOOP"], "sum"), (C["FORWARD"], "pick"), (C["SWITCH"], "code"), (C["GUARDED"], "count"), (C["HELPERS"], "helpers"), (C["FIELDS"], "field"),
           (C["DEREF"], "deref"), (C["STRIDE_HELPER"], "stride")]
EXTRA = [("s32 mix(s32 *p, s32 n)\n{\n  s32 i;\n  s32 x;\n  x = *((s32 *) (((char *) p) + 8));\n  do\n  {\n    x += 2;\n  } while (0);\nloop_1:\n  x += 1;\n  if (x < 3) goto loop_1;\n  if (n) { p[0] = 1; } else { p[0] = 1; }\n  return x;\n}\n", "mix"),
         ("s32 two(s32 a)\n{\n  s32 r;\n  r = 0;\n  if (a == 1) goto out;\n  r = 5;\n  if (a == 2) goto out;\n  r += 1;\nout:\n  return r;\n}\n", "two"),
         ("s32 w(s32 n)\n{\n  s32 i;\n  i = 0;\n  while (i < n) {\n    if (i == 3) goto done;\n    i += 1;\n  }\ndone:\n  return i;\n}\n", "w"),
         ("s32 ph(void)\n{\n  s32 __repair_phase_a;\n  s32 __repair_phase___repair_phase_a;\n  s32 __repair_phase_b;\n  __repair_phase_a = 1;\n  __repair_phase___repair_phase_a = 2;\n  __repair_phase_b = 3;\n  return __repair_phase_a + __repair_phase___repair_phase_a + __repair_phase_b;\n}\n", "ph")]
EDITS = [("goto loop_1", "goto loop_2"), ("loop_1:", "loop_1:\n  continue;"), ("if (i < n) goto loop_1;", "if (i < n) { goto loop_1; }"), ("total += p[i];", "total += p[i];\n  if (total > 99) break;"),
         ("  s32 total;\n", "  s32 total;\n  s32 extra = 0;\n"), ("if (a >= b) goto block_3;", "if (a) r = 1;\n  else if (a >= b) goto block_3;"), ("block_3:", "block_3: ;"), ("block_3:\n", ""),
         ("goto block_9;", "r += 1;"), ("block_9:", "block_9: r++;"), ("  default:", "  case 3:"), ("while (i < n);", "while (i < n + 1);"), ("if (i < n)", "if (i++ < n)"),
         ("i += 1;", "i += 1; break;"), ("inline static", "static"), ("inline_fn2(s32 arg0", "inline_fn2(u8 arg0"), ("return arg0 + arg1;", "return arg0 + arg0 + arg1;"),
         ("inline_fn2(x, inline_fn2(x, 3))", "inline_fn2(p[0]++, 3)"), ("s32 *p, s32 x", "s32 *p, s32 x, s32 y"), ("int value;", "short value;"), ("unsigned char pad[8];", ""),
         ("__repair_literal = 2;", "__repair_literal = 2; __repair_literal = 3;"), ("__repair_phase_x", "__repair_phase_y"), ("(char *) arg0)", "(char *) arg0) "), ("+ 0x10", "+ 0"),
         ("+ 0)", "+ 0x0)"), ("(u8 *)", "(s16 *)"), ("return", "do { } while (0); return"), ("{\n", "{\n  do { s32 q; } while (0);\n"), ("char *add_bytes", "int *add_bytes"),
         ("char *base", "float base"), ("__repair_field_8 *) p)->value", "__repair_field_8 *) p)->value + ((__repair_field_8 *) p)->value")]


def source(rng):
    k = rng.random()
    src, name = rng.choice(SOURCES + EXTRA) if k < .9 else rng.choice(SOURCES)
    src = mutate(rng, src, EDITS, rounds=(0, 0, 0, 1, 1, 2))
    if rng.random() < .1:
        src = src.replace("\n", "\n\n", 1)
    return src, name if rng.random() < .96 else "nope"


def args2(rng):
    return list(source(rng))


def args3(rng):
    src, name = source(rng)
    return [src, name, rng.choice(["", "", "", "extern s32 data[8];"])]


FUNCTIONS = {"clean_rewrite.variants": args3, "clean_rewrite.levels": args3, "clean_rewrite.clean": args3, "clean_rewrite.plain": args3,
             "clean_rewrite.structure": args2, "clean_rewrite.scaffold": args2, "clean_rewrite.spelling": args2}
