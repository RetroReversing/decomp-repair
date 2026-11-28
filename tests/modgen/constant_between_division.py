"""Generators for constant_between_division: `a = 1.0f / call(..);` followed by a constant assignment."""
from .wave5_l_common import wrap

NAMES = ["f", "func_80001234", "norm"]
BETWEEN = ["", "    foo(1);\n", "    if (x) { y = 2; }\n", "    z = 3.0f;\n", "    bar(zero);\n", "    while (k) { k--; }\n", "    q = a ? b : c;\n",
           "    s::t = 1;\n", "    /* c */\n", "    w = 4;\n", "    return;\n"]
CONSTS = ["zero = 0.0f;", "zero = 0;", "inv = 2.0f;", "one = -1.5e3f;", "k = 0x10;", "k = .5f;", "m = 7u;", "zero = x;"]
DIVS = ["inv = 1.0f / sqrtf(x);", "inv = 2 / f(a, g(b));", "inv=1.0f/sqrtf (x);", "inv = 1.0f / x;", "r = 0x10 / h();", "inv = 1.0f / sqrtf(x)", "inv = -1.0f / sqrtf(x);"]


def args(rng):
    name = rng.choice(NAMES)
    body = ""
    for _ in range(rng.randint(1, 3)):
        body += "    " + rng.choice(DIVS) + "\n" if rng.random() < .8 else "    " + rng.choice(DIVS) + " "
        for _ in range(rng.randint(0, 2)):
            body += rng.choice(BETWEEN)
        body += "    " + rng.choice(CONSTS) + rng.choice(["\n", " ", "\n\n"])
    if rng.random() < .08:
        body = "    volatile int v;\n" + body
    src = wrap(rng, name if rng.random() < .96 else "other", body, "", "void", "f32 x")
    return [src, name]


FUNCTIONS = {"constant_between_division.variants": args}
