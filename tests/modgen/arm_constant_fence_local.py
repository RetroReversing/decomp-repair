"""Generators for arm_constant_fence_local (tests/module_diff.py): a braced block storing one literal on both sides of a call."""
from . import common

NAME = "func_80001000"


def variants(rng):
    lit = rng.choice(["0x2000", "0x80", "8192", "0x12345", "0x2000", "0X20", "1", "0", "012" if rng.random() < .05 else "5", "0x2000U"])
    other = rng.choice(["0x80", "0x40", "0"])
    lines = []
    if rng.random() < .5:
        lines.append("        u8 tmp;")
    lines.append(f"        a = b = {other};")
    lines.append(f"        scale = {lit};")
    if rng.random() < .85:
        lines.append(f"        part = {rng.choice(['spawn', 'if', 'sizeof'])}();")
    lines.append(f"        part->scale = {lit};")
    if rng.random() < .3:
        lines.append(f"        q->w = {lit};")
    inner = "\n".join(lines)
    body = f"    if (ready) {{\n{inner}\n    }}\n"
    if rng.random() < .3:
        body += f"    while (n) {{ x = {lit}; k(); y = {lit}; }}\n"
    if rng.random() < .05:
        body += "    asm(\"nop\");\n"
    if rng.random() < .05:
        body = "#if 1\n" + body + "#endif\n"
    pre = "    s32 size;\n" if rng.random() < .1 else ""
    src = "void %s(void) {\n%s%s}\n" % (NAME, pre, body)
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    hdr = rng.choice(["", "", "int size2;"])
    args = [src, NAME if rng.random() < .96 else "zz"]
    if rng.random() < .5:
        args.append(hdr)
    return args


FUNCTIONS = {"arm_constant_fence_local.variants": variants}
