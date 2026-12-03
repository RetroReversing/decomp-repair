"""Generators for range_assignment_switch_repairs: range-test compare trees over one variable whose leaves assign constants."""
from . import common

K = common.test_constants("range_assignment_switch_repairs")
SOURCE = K["SOURCE"]
EDITS = [("0x1A", "26"), ("0x1B > ((s32) state)", "state < 0x1B"), ("var = 3;\n      if", "var = three;\n      if"), ("state != 0x19", "state != 0x1AU"),
         ("var = 2;", "h(); var = 2;"), ("s32 state;", "u32 state;"), ("s32 state;", "unsigned int state;"), ("state == 0x1B", "state >= 0x1B"),
         ("if (state)\n      {", "if (!state)\n      {"), ("var = 1;\n      }\n    }\n  }", "var = 4;\n      }\n    }\n  }"), ("0x19", "-0x19"),
         ("  else\n  {\n    var = 2;", "  else if (state == 5)\n  {\n    var = 2;"), ("gAction = var;\n", "gAction = var;\n  var = 7;\n"), ("state", "st"),
         ("  state = *gState;", "  three = 3;\n  state = *gState;"), ("s32 var;", "s32 var;\n  s32 three;"), ("0x1B", "0x1b"), ("{\n      var = 3;", "{\n      var = 03;"),
         ("var = 2;", "var = 0x2;"), ("var = 3;", "var = 3L;"), ("(s32) state", "(int) state"), ("\n  g(gAction);\n", "")]


def args(rng):
    src = SOURCE
    for _ in range(rng.choice([0, 0, 1, 1, 2, 3])):
        old, new = rng.choice(EDITS)
        src = src.replace(old, new, 1)
    if "three" in src and "three = 3" not in src and rng.random() < .5:
        src = src.replace("  state = *gState;", "  three = 3;\n  state = *gState;")
    if rng.random() < .1:
        src = src.replace("\n", "\n\n" if rng.random() < .5 else "\r\n", 3)
    if rng.random() < .1:
        src = src.rstrip("\n")
    return [src, rng.choice(["f"] * 12 + ["g", "missing"])]


FUNCTIONS = {"range_assignment_switch_repairs.variants": args}
