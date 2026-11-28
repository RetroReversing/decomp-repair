"""Generators for high_half_halfword (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "lookup", "f"]
ASSIGN = ["t = word >> 16;", "t = (u32) word >> 16;", "t = word >> 0x10;", "t = (s32)word >> 16;", "t = other >> 8;", "t = word >> 16; t = 1;"]
READS = ["x = t & 0xFF;", "x = (t << 8) | y;", "x = t + 1;", "x = t >> 4;", "x = (t >> 8) & 1;", "x = t / 2;", "x = t < 3;", "g(t);", "x = a->b + t;", "x = f32_val * t;", "x = t | (word << 16);", "if (t) { y = 1; }", "p = &t;", "x = t ? 1 : 2;", "x = (a >> 2) + t;", "x = t >>> 1;", "x = (a >>> 2) + t;"]


def function(rng, name):
    ty = rng.choice(["u32", "u32", "s32", "int", "unsigned int", "unsigned"])
    word_ty = rng.choice(["u32", "u32", "unsigned int", "s32", "int"])
    decls = [f"{ty} t;", f"{rng.choice(['s32', 'u32', 'int'])} x;"]
    if rng.random() < .3:
        decls.append("volatile int v;" if rng.random() < .3 else "int y;")
    body = [rng.choice(ASSIGN)]
    for _ in range(rng.randint(1, 3)):
        body.append(rng.choice(READS))
    if rng.random() < .15:
        body.insert(0, common.c_text(rng, 4))
    return "void %s(%s word, int other) {\n  %s\n  %s\n}\n" % (name, word_ty, "\n  ".join(decls), "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name, ""]


FUNCTIONS = {"high_half_halfword.variants": variants}
