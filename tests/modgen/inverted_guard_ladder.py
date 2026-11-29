"""Generators for inverted_guard_ladder: the module's own nested `!=` ladder with a shared `goto` tail (and the flat variant
with `goto_shared_tail` as the first start), ladders of varying depth, arms without braces, indentation changes, and mutations
that break the ladder (a level with more than the next test, other variables, `==` already in order)."""
import re
from . import common

C = common.test_constants("inverted_guard_ladder")
LADDER = C["LADDER"]


def ladder(rng):
    n = rng.randint(2, 5)
    var = rng.choice(["mode", "x", "kind"])
    ks = [rng.choice(["0", "1", "2", "3", "0x10", "-1", "5u"]) if rng.random() < .3 else str(i) for i in range(n)]
    ind = lambda k: "    " * (k + 1)
    brace = rng.random() < .8
    arm = lambda k, body: ("{\n" + ind(k + 1) + body + "\n" + ind(k) + "}") if brace else ("{ " + body + " }" if rng.random() < .5 else body.rstrip(";") + ";")
    def build(i, depth):
        if i == n - 1:
            return f"{ind(depth)}if ({var} == {ks[i]}) " + arm(depth, f"v = {i};") + "\n"
        inner = build(i + 1, depth + 1)
        return (f"{ind(depth)}if ({var} != {ks[i]}) {{\n" + inner + f"{ind(depth)}}} else " + arm(depth, f"v = {i + 10};") + "\n")
    body = build(0, 0)
    if rng.random() < .3:
        body = body.replace(f"{var} != ", f"{var}!=", 1)
    return f"void f(int {var}) {{\n    int v;\n" + body + "    out(v);\n}\n"


EDITS = [
    ("mode != 0", "mode == 0"), ("mode != 1", "mode != 1 && arg0"), ("    mode = level();\n", "    mode = level();\n    foo();\n"), ("goto block_12;", "goto block_13;"),
    ("            if (mode == 2) {", "            if (mode == 2 && arg0) {"), ("        } else {\n            var_v1", "        } else {\n            h();\n            var_v1"),
    ("    } else {\n        var_v1", "    } else if (arg0) {\n        var_v1"), ("mode != 0", "other != 0"), ("*var_v1 = var_v0;", "*var_v1 = var_v0 + 1;"),
    ("var_v0 = *var_v1 + 0x3E80;", "var_v0 = *var_v1 + 16000;"), ("var_v1 = (arg0 * 4) + table;\n                var_v0", "var_v1 = 4 + table;\n                var_v0"),
    ("(arg0 * 4) + table", "&words[arg0]"), ("var_v0 = *var_v1 + 0x2EE0;", "var_v0 = *var_v1 - 0x2EE0;"), ("s32 var_v0;", "s32 var_v0;\n    s32 q;"),
    ("mode != 1", "mode != 0x1"), ("mode != 1", "mode != 1U"), ("                goto block_12;\n            }", "                goto block_12;\n            }\n            x();"),
]


def args(rng):
    r = rng.random()
    if r < .45:
        src = common.mutate(rng, LADDER, EDITS, rounds=(0, 0, 1, 1, 2))
        name = "score"
    elif r < .9:
        src = ladder(rng)
        name = "f"
        if rng.random() < .2:
            src = common.mutate(rng, src, [("!=", "=="), ("else", "else if (q)"), ("v = 1;", "v = 1; w();")], rounds=(1,))
    else:
        src = "void f(int x) {\n    if (x == 0) {\n        a();\n    } else if (x == 1) {\n        b();\n    }\n}\n"
        name = "f"
    if rng.random() < .03:
        src = src.replace("}", "", 1)
    return [src, name if rng.random() < .97 else "other"]


FUNCTIONS = {"inverted_guard_ladder.variants": args}
