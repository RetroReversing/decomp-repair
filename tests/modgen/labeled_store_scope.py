"""Generators for labeled_store_scope (tests/module_diff.py): label-led constant array stores, macros, case labels."""
from . import common

NAMES = ["func_80001000", "update", "f"]


def store(rng):
    label = rng.choice(["again", "L1", "retry", "case", "default", "loop_", "x"])
    sep = rng.choice([":", " :", ": ", "::", ":\n"])
    arr = rng.choice(["table", "buf", "D_80002000", "again"])
    idx = rng.choice(["0", "i", "idx", "0x10", "3u", "L1"])
    val = rng.choice(["0", "1", "0xFF", "5u", "7L"])
    return f"{label}{sep}{arr}[{rng.choice(['', ' '])}{idx}{rng.choice(['', ' '])}] = {val};"


def function(rng, name):
    body = [rng.choice([store(rng), "x = 1;", common.c_text(rng, 3)]) for _ in range(rng.randint(0, 5))]
    return "void %s(void) {\n  %s\n}\n" % (name, "\n  ".join(body))


def variants(rng):
    name = rng.choice(NAMES)
    src = function(rng, name) if rng.random() < .93 else common.c_text(rng, 8)
    if rng.random() < .15:
        src = rng.choice(["#define table 1\n", "#undef idx\n", "# define L1 2\n"]) + src
    header = rng.choice(["", "", "#define again 1\n", "#define retry 0\n", "int __LINE__;" if rng.random() < .3 else "#undef i\n"])
    if rng.random() < .05:
        src += "\nint z = __COUNTER__;"
    return [src, name, header]


FUNCTIONS = {"labeled_store_scope.variants": variants}
