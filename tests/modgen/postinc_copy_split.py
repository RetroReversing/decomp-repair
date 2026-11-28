"""Generators for postinc_copy_split (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "mix", "f"]
TYPES = ["s32", "int", "unsigned int", "u8", "short", "float"]


def stmt(rng):
    d, v = rng.choice(["x", "index", "i", "y"]), rng.choice(["v", "var_s0", "p", "x"])
    sp = rng.choice(["", " "])
    return rng.choice([f"{d} = {v}++;", f"{d}={v}--;", f"{d} = {v} {sp}++ ;", f"if (c) {d} = {v}++;", f"{d} = {v}+1;", f"s32 = {v}++;"])


def function(rng, name):
    decls = []
    for n in ["x", "index", "i", "y", "v", "var_s0"]:
        if rng.random() < .7:
            decls.append(f"{rng.choice(TYPES)} {n};")
    body = [stmt(rng) if rng.random() < .7 else common.c_text(rng, 3) for _ in range(rng.randint(1, 5))]
    extra = rng.choice(["", "", "", "asm(\"nop\");", "volatile_x();"])
    if rng.random() < .05:
        decls.append("__repair_postinc_0 = 1;")
    return "void %s(void) {\n  %s\n  %s\n  %s\n}\n" % (name, " ".join(decls), "\n  ".join(body), extra)


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["\n".join(parts), name]


FUNCTIONS = {"postinc_copy_split.variants": variants}
