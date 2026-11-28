"""Generators for void_sum_return (tests/module_diff.py): `G = P + K;` stores in void functions, with an `addiu $v0` before the `jr $ra`."""
from . import common

NAME = "func_80001000"


def variants(rng):
    p = rng.choice(["arg0", "arg1"])
    g = rng.choice(["D_800B2D64", "gSum"])
    k = rng.choice(["0x300", "8", "0x10", "0"])
    ret = rng.choice(["void", "void", "void", "s32", "void *"])
    params = rng.choice([f"s32 {p}", f"s32 arg0, s32 arg1", f"void", f"u8 *{p}, s32 arg1"])
    lines = [f"    {g} = {p} + {k};"]
    if rng.random() < .7:
        lines.append(f"    h({g}, q, 0x80);")
    if rng.random() < .3:
        lines.append(f"    x = {g};")
    if rng.random() < .2:
        lines.append(f"    {rng.choice([g, p])} = 1;")
    if rng.random() < .1:
        lines.append(f"    {p}++;")
    if rng.random() < .1:
        lines.append("    return;")
    if rng.random() < .05:
        lines.append("    asm(\"nop\");")
    src = "%s %s(%s) {\n%s\n}\n" % (ret, NAME, params, "\n".join(lines))
    if rng.random() < .15:
        src = f"void {NAME}({params});\n" + src
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    delay = rng.choice(["nop", "addiu $sp, $sp, 0x18"])
    c = rng.choice(["0x80", "128", "-4", "0", "08", "0x0"])
    asm = f"lw $ra, 0x14($sp)\n addiu $v0, $s0, {c}  # sum\n jr $ra\n {delay}"
    if rng.random() < .15:
        asm = "jal func_x\nnop\n" + asm
    if rng.random() < .15:
        asm = asm.replace("jr $ra", "jr $ra\n jr $ra")
    if rng.random() < .1:
        asm = asm.replace("$s0", "$zero")
    header = rng.choice(["", "", "void %s(s32);" % NAME, "/* void %s(); */" % NAME, "s32 %s(s32);" % NAME])
    return [src, NAME if rng.random() < .96 else "zz", asm if rng.random() < .95 else "", header]


FUNCTIONS = {"void_sum_return.variants": variants}
