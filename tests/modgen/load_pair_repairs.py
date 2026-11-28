"""Generators for load_pair_repairs (tests/module_diff.py): MMIO-style paired loads before an if."""
from . import common

TYPES = ["u32", "s16", "u8", "unsigned int", "unsigned  char", "short", "int", "char", "float", "unsigned long"]
ADDRS = ["0xA4040010", "0xA4600000 + 4", "base", "(0xA4300008)", "p->x", "i++", "x = 3", "f(1)", "a, b", "0xA0000000", "a ? b : c", "x - 4"]


def load(rng, dest):
    t = rng.choice(TYPES)
    a = rng.choice(ADDRS) if rng.random() < .3 else rng.choice(ADDRS[:5])
    l = rng.choice(["(", ""])
    r = ")" if l else rng.choice(["", ")"])
    return f"{dest} = {l}*({t} *)({a}){r};"


def variants(rng):
    n1, n2 = rng.choice(["a", "b", "stat", "t0"]), rng.choice(["b", "c", "stat2", "t0"])
    sep = rng.choice(["\n    ", " ", "", "\n"])
    mid = rng.choice(["", "", "x = 1;\n    ", "y = f(2);"]) if rng.random() < .2 else ""
    tail = rng.choice(["if (a & 1) {", "x = a + 1; if (b) {", "while (a) {", "if(", "  if (x", "y = f(a); if (", "\n    if (a)"])
    body = f"    {load(rng, n1)}{sep}{mid}{load(rng, n2)}{rng.choice(['', ' ', chr(10) + '    '])}{tail}\n    }}\n"
    if rng.random() < .3:
        body += f"    {load(rng, 'q')}\n    {load(rng, 'r')}\n    if (q) {{}}\n"
    src = f"void func_80001000(void) {{\n{body}}}\n"
    if rng.random() < .1:
        src = src.replace("    ", "#if 1\n    ", 1)
    if rng.random() < .1:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 9 + ["nope"])]


FUNCTIONS = {"load_pair_repairs.variants": variants}
