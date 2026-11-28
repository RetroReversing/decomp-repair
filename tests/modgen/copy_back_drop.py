"""Generators for copy_back_drop (tests/module_diff.py): `a = b; b = a;` pairs followed by assorted statements."""
from .wave5_l_common import wrap, noise

NAME = "func_80001234"


def make(rng):
    body = ["    s32 level;", "    s32 j;", "    s32 row;"]
    for _ in range(rng.randint(1, 3)):
        a, b = rng.choice([("level", "j"), ("j", "level"), ("row", "j"), ("j", "j")])
        pre = rng.choice(["    ", "\t", "    \n    ", ""])
        sp = rng.choice(["\n    ", " ", "\n"])
        body.append("%s%s = %s;%s%s = %s;" % (pre, a, b, sp, b, a))
        c = rng.random()
        nxt = rng.choice([
            "    row = col - j;", "    row = col - level;", "    row = foo(j);", "    row = j++;", "    row = col - j - level;",
            "    row = (s32) j;", "    row == j;", "    other = sizeof(j);", "    row = j * 2;", "    j = col;", "    if (j) { row = 1; }", "    row = col +\n j;",
            "    z = j;", "    temp = col - j;",
        ])
        if c < .8:
            body.append(nxt)
        body += noise(rng, rng.randint(0, 1))
    src = wrap(rng, NAME, "\n".join(body))
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"copy_back_drop.variants": make}
