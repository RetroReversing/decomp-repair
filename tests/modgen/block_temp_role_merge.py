"""Generators for block_temp_role_merge (tests/module_diff.py): the decoder pass of tests/test_block_temp_role_merge.py, mutated
(temporaries bare or initialised, survivors read later, macros, volatiles, loops) so both the repair and its refusals occur."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

PASSES = test_constants("block_temp_role_merge")["PASSES"]
EDITS = [("  } while (k < n);\n", "  } while (k < n);\n  tab[1] = a;\n"), ("tab[k] = ent + cd;", "tab[k] = ent + cd + a;"),
         ("    u32 cd = t[k];\n", "    u32 cd;\n    cd = t[k];\n"), ("    u32 cd = t[k];\n", "    u32 cd;\n    tab[1] = cd;\n    cd = t[k];\n"),
         ("  u32 a;\n", "  u32 a;\n  u32 b;\n"), ("  u32 a;\n", "  u32 a;\n  u16 c;\n"), ("  u32 a;\n", "  volatile u32 a;\n"),
         ("  u32 k;\n  a = t[0];", "  u32 k = 0;\n  a = t[0];"), ("a = t[0];", "tab[2] = a; a = t[0];"), ("a = t[0];\n", "a = t[0];\n  b = a;\n"),
         ("    u16 ent = tab[cd & 7];\n", "    u16 ent = tab[cd & 7];\n    u32 q = ent + 1;\n"), ("tab[k] = ent + cd;", "tab[k] = ent + cd + q;"),
         ("  do {", "  while (k < n) {"), ("  } while (k < n);", "  }"), ("    k++;\n", "    k++;\n    cd = 2;\n"),
         ("u32 cd", "int cd"), ("u32 cd", "u32 *cd"), ("tab[k] = ent + cd;", "tab[k] = ent + cd; f(&cd);"), ("ent + cd", "ent + cd /* a */"),
         ("  u32 k;\n", "  u32 k;\n  u32 m;\n"), ("(u32 *t,", "(u32 *t, u32 a2,"), ("void f", "#define GET(d) d = a\nvoid f"),
         ("  a = t[0];\n", "  a = t[0];\n  {\n    u32 w = t[1];\n    tab[3] = w;\n  }\n"), ("a = t[0];", "for (a = 0; a < 3; a++) { tab[a] = 0; }")]


def args(rng):
    src = mutate(rng, PASSES, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["f"] * 25 + ["g"])]


FUNCTIONS = {"block_temp_role_merge.variants": args}
