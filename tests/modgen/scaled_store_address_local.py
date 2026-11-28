"""Generators for scaled_store_address_local (tests/module_diff.py)."""
from . import common

NAMES = ["mark", "func_80001000", "f"]
BASES = ["object", "buf", "p"]


def store(rng, base):
    k = rng.choice(["0x1fc", "4", "0X10", "0"])
    idx = rng.choice(["i", "id", "j"])
    s = rng.choice(["8", "2", "0x10"])
    sc = rng.choice([f"({idx} * {s})", f"{idx} * {s}", f"( {idx}*{s} )"])
    inside = rng.choice([f"{k} + {sc}", f"{sc} + {k}", f"{k} + {sc}", f"{k} + {sc} + 1", f"{idx}", f"{sc} - {k}"])
    value = rng.choice(["1", "id + 1", "i++", "f(i)", "(i = 2)", "x == 2", "0"])
    eq = rng.choice(["=", "=", "=", "=="])
    return f"{base}[{inside}] {eq} {value};"


def function(rng, name):
    bases = rng.sample(BASES, rng.randint(1, 2))
    types = {b: rng.choice(["u8", "u8", "s8", "char", "unsigned char", "int", "u16"]) for b in bases}
    params = ", ".join(f"{t} *{b}" for b, t in types.items())
    body = ["short i;", "i = table[id];"]
    for _ in range(rng.randint(0, 4)):
        body.append(rng.choice(["{s}", "{s}", "if (i != -1) {{ {s} }}", "x = 1;", "{s} {s}", "y = {b}[0];", "/* {s} */", common.c_text(rng, 2).replace("{", "(").replace("}", ")")]
                               ).format(s=store(rng, rng.choice(bases)), b=bases[0]))
    if rng.random() < .05:
        body.append(rng.choice(["volatile int v;", "asm(\"nop\");"]))
    if rng.random() < .1:
        body.append("int addr1;")
    return "int %s(%s, int id)\n{\n    %s\n    return 0;\n}\n" % (name, params, "\n    ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    parts = [function(rng, n) for n in rng.sample(NAMES, rng.randint(1, 2))]
    if rng.random() < .9 and not any(f" {name}(" in p for p in parts):
        parts.append(function(rng, name))
    rng.shuffle(parts)
    return ["typedef unsigned char u8;\n" + "\n".join(parts), name]


FUNCTIONS = {"scaled_store_address_local.variants": variants}
