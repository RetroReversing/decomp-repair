"""Generators for loop_tail_update_order_repairs: counter-update pairs at do-while tails, for headers and in bodies."""
import random as _r
from .wave5_l_common import wrap

NAMES = ["f", "func_80001234", "clear"]
STEPS = ["i += 1;", "offset += 0x1A0;", "i++;", "++j;", "k -= 4;", "i--;", "--offset;", "offset += 416;", "i += 1;", "x = 1;", "i += 2;"]
HEADS = ["for (i = 0; i < n; i++, off += 0x1a0)", "for (i = 0; i < n; i++, i++)", "for (i = 0; i < n; ++i, off -= 4)",
         "for (;;i++, j--)", "for (i = 0; i < n; i += 1)"]


def body(rng):
    out = []
    for _ in range(rng.randint(1, 4)):
        out.append("        " + rng.choice(["p[i] = 0;", "q = i;", "foo(i);"]))
    a, b = rng.choice(STEPS), rng.choice(STEPS)
    out += ["        " + a, "        " + b]
    return "\n".join(out)


def block(rng):
    kind = rng.choice(["do", "do", "for", "while", "plain", "hdr", "hdr"])
    if kind == "do":
        return "    do {\n%s\n    } while (i < n);" % body(rng)
    if kind == "for":
        return "    for (i = 0; i < n; i++) {\n%s\n    }" % body(rng)
    if kind == "while":
        return "    while (i < n) {\n%s\n        if (i) goto L;\n    }" % body(rng)
    if kind == "hdr":
        return "    %s {\n        p[i] = 0;\n    }" % rng.choice(HEADS)
    return "    " + rng.choice(STEPS) + " " + rng.choice(STEPS) + "\n    x = 2;"


def args(rng):
    name = rng.choice(NAMES)
    src = wrap(rng, name if rng.random() < .95 else "other", "\n".join(block(rng) for _ in range(rng.randint(1, 3))))
    return [src, name]


FUNCTIONS = {"loop_tail_update_order_repairs.variants": args}
