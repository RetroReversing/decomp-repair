"""Generators for dispatch_byte_local (tests/module_diff.py): m2c's `if (E OP K) { ... goto D; } D: switch (E)` and the
`while (E OP K) { switch (E) {` forms over a byte read through a pointer."""
from . import common
from .wave3_m_common import func


def args(rng):
    ptr = rng.choice(["code", "p", "ip"])
    ty = rng.choice(["u8", "u8", "unsigned char", "s8", "char", "signed char", "u16", "s32", "unsigned int"])
    expr = rng.choice([f"*{ptr}", f"{ptr}[0]", f"{ptr}[ 1 ]", f"* {ptr}", f"{ptr}[0x2]", "other[0]", "*q"])
    expr2 = expr if rng.random() < .85 else rng.choice([f"{ptr}[1]", f"*{ptr}", "*q"])
    op = rng.choice(["==", "!=", "<", ">", "<=", ">="])
    k = rng.choice(["12", "0x0C", "0", "255"])
    decl = rng.choice(["    {ty} *{ptr};\n", "    const {ty} *{ptr};\n", "    register {ty} * {ptr};\n", "    {ty} *{ptr}, *q;\n", ""]).format(ty=ty, ptr=ptr)
    inner = rng.choice(["        x = 1;", f"        {ptr} += 1;", f"        {ptr}[0] = 3;", "        f(1);", "        *q = 2;", f"        {ptr}++;", ""])
    label = rng.choice(["D", "D", "L2"])
    if rng.random() < .6:
        body = (f"{decl}    if ({expr} {op} {k}) {{\n{inner}\n        goto {label};\n    }}\n    {label}: switch ({expr2}) {{\n        case 1: x = 1; break;\n"
                f"        default: break;\n    }}")
        if rng.random() < .2:
            body = body.replace("goto D;", "goto L9;")
    else:
        body = (f"{decl}    while ({expr} {op} {k}) {{\n        switch ({expr2}) {{\n            case 1: x = 1; break;\n        }}\n{inner}\n    }}")
    if rng.random() < .1:
        body = "    int op;\n" + body
    if rng.random() < .06:
        body = "    volatile int v;\n" + body
    if rng.random() < .1:
        body += "\n    " + common.c_text(rng, 4)
    return [func(rng, body), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"dispatch_byte_local.variants": args}
