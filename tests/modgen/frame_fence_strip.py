"""Generators for frame_fence_strip (tests/module_diff.py): `(void) (&x);` fences, dead `if (0) goto L;` ladders and their labels."""
from . import common
from .wave3_m_common import func


def stmt(rng):
    return rng.choice([
        "(void) (&temp_v0);", "(void)&x;", "  ( void ) ( & y ) ;", "(void)(&x);", "(void) x;", "(void) (&x[1]);",
        "x = 1;", "y = x + 1;", "foo(x);", "if (0) goto L1;", "if (0) { goto L1; }", "if (0 != 0) goto L2;", "if (FALSE) { goto L2; }",
        "if (false) goto L1;", "if (1) goto L1;", "goto L1;", "if (0) { goto L1; x = 1; }", "if (0)\n        goto L2;",
    ])


def label(rng):
    return rng.choice(["L1:", "L2:", "L1: {", "L2:\n    { s32 t; t = 1; }", "L1:\n    { x = 2; y = 3; }", "L1: { x = 2; break; }",
                       "L2: { case 1: x = 1; }", "L1:\n    {\n        x = 3;\n    }", "L1: ;", "loop:\n    { x = 1; }"])


def args(rng):
    items = []
    for _ in range(rng.randint(1, 7)):
        k = rng.random()
        items.append("    " + (label(rng) if k < .25 else stmt(rng)))
        if items[-1].rstrip().endswith("{"):
            items.append("        x = 1;\n    }")
    body = "\n".join(items)
    if rng.random() < .1:
        body += "\n    asm(\"nop\");"
    if rng.random() < .06:
        body += "\n    switch (x) { case 1: break; }"
    if rng.random() < .08:
        body += "\n    " + common.c_text(rng, 4)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "missing"]


def one(rng):
    return args(rng)


FUNCTIONS = {"frame_fence_strip.variants": args, "frame_fence_strip.strip_address": one, "frame_fence_strip.strip_goto": one}
