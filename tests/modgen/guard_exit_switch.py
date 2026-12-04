"""Generators for guard_exit_switch: runs of exiting `if (v == K)` guards in a switch arm or at a function's end."""
import random

from . import common

K = common.test_constants("guard_exit_switch")
SOURCE = K["SOURCE"]
RETURN = """typedef int s32;
s32 check(s32);
void start(s32);

void run(s32 v)
{
    if (v == 3) {
        start(1);
        return;
    }
    if (v == 5) {
        start(2);
        return;
    }
    start(v + 1);
}
"""
LOOP = """typedef int s32;
s32 check(s32);
void run(s32 v)
{
    while (v) {
        if (v == 3) {
            break;
        }
        if (v == 5) {
            break;
        }
        v = check(v);
    }
}
"""
EDITS_STEP = [("r == 2", "r == 1"), ("r == 2", "r == 0x2"), ("break;\n        }\n        if (r == 2)", "return;\n        }\n        if (r == 2)"),
              ("r = check(o);", "r = 4;"), ("o->sub = 1;", "o->sub = r;"), ("        if (r == 2) {", "        else if (r == 2) {"), ("start(o, 0x36);", "r = 0;"),
              ("    case 2:\n        o->timer = 0;\n        break;", "    case 2:\n        r = check(o);\n        if (r == 1) {\n            o->state = 3;\n            break;\n        }\n        if (r == 2) {\n            start(o, 0x35);\n            break;\n        }\n        o->timer = 0;\n        break;"),
              ("    s32 r;\n", "    s32 r, t;\n"), ("case 1:", "case 1: /* c */"), ("switch (o->state) {", "while (1) {"), ("r == 1", "r == 1 "), ("r++", "r++"),
              ("        break;\n    case 2:", "    case 2:"), ("        r = check(o);\n", "        r = check(o);\n\n"), ("void step", "static void step"), ("r = check(o);", "o->timer = r = check(o);")]
EDITS_RET = [("v == 5", "v == 3"), ("v == 5", "v == 0x5"), ("start(1);\n        return;", "start(1);\n        v = 2;\n        return;"), ("return;\n    }\n    start", "return;\n    }\n    else if (v) {\n        start(5);\n    }\n    start"),
             ("start(v + 1);", "v = start(v + 1);"), ("    if (v == 3) {", "    v = check(v);\n    if (v == 3) {"), ("    if (v == 5) {", "    if (v == 4) {\n        return;\n    }\n    if (v == 5) {"), ("void run(s32 v)", "s32 run(s32 v)"),
             ("return;\n    }\n    if (v == 5)", "return 1;\n    }\n    if (v == 5)"), ("    start(v + 1);", "    start(v + 1);\n    return;"), ("v == 3", "v++ == 3"), ("v == 3", "v == 3U")]
EDITS_LOOP = [("break;", "return;"), ("v == 3", "v == 4"), ("while (v) {", "switch (v) {"), ("v = check(v);", "break;")]
EDITS_TWO = [("start(o, 0x36);", "r = 2;")]


def args(rng):
    kind = rng.choice(["step"] * 6 + ["run"] * 3 + ["loop"])
    if kind == "step":
        src, name, edits = SOURCE, "step", EDITS_STEP
    elif kind == "run":
        src, name, edits = RETURN, "run", EDITS_RET
    else:
        src, name, edits = LOOP, "run", EDITS_LOOP
    src = common.mutate(rng, src, edits, rounds=(0, 0, 1, 1, 2))
    if rng.random() < .1:
        src = src.replace("\n    ", "\n\t", 3)
    if rng.random() < .05:
        src = src.rstrip("\n")
    if rng.random() < .05:
        src += common.c_text(rng, 6)
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"guard_exit_switch.variants": args}
