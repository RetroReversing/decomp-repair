"""Generators for arm_scratch_block_locals (tests/module_diff.py): the switch of tests/test_arm_scratch_block_locals.py, mutated
(names read outside, set late or conditionally, redeclared in an arm, address taken, braces lost) so refusals occur too."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from modgen.common import mutate, test_constants  # noqa: E402

SOURCE = test_constants("arm_scratch_block_locals")["SOURCE"]
EDITS = [("out[3] = 0;", "out[3] = x;"), ("x = p[i];\n        y = p[i + 1];", "y = x;\n        x = p[i];"), ("x = p[i];", "if (n) x = p[i];"),
         ("      x = p[1];", "      u8 x;\n      x = p[1];"), ("out[0] += x + y;", "out[0] += x + y; f(&x);"), ("  u8 y;\n", "  u8 y;\n  u8 w;\n"),
         ("      break;\n", "      w = 1;\n      break;\n"), ("case 2:", "case 2:\n    case 3:"), ("goto done;", "return;"), ("goto done;", "break;"),
         ("      x = p[1];\n      y = x;", "      y = 1;\n      x = y;"), ("  done:\n", "  done:\n  y = 1;\n"), ("switch (p[0])", "switch (p[0] + 1)"),
         ("  u8 x;\n", "  u8 x; \n"), ("      for (i = 0; i < n; i++)\n      {\n        x = p[i + 2];", "      while (n--)\n      {\n        x = p[i + 2];"),
         ("x = p[i + 2];", "{ x = p[i + 2]; }"), ("    case 1:", "    case 1: lab:"), ("case 0:", "default:"), ("  s32 i;", "  s32 i; u8 q;"),
         ("x * y", "x * y + x"), ("out[2] = y;", "out[2] = y; /* x */"), ("/* x */", ""), ("  switch", "  /* c */ switch"), ("}\n  done", "  done"),
         ("out[1] += x * y;\n      }", "out[1] += x * y;\n")]


def args(rng):
    src = mutate(rng, SOURCE, EDITS, rounds=(0, 0, 1, 1, 2, 3))
    return [src, rng.choice(["walk"] * 25 + ["nope"])]


FUNCTIONS = {"arm_scratch_block_locals.variants": args}
