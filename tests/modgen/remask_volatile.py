"""Generators for remask_volatile (tests/module_diff.py): narrow loads the next instruction masks, and the externs they name."""
from . import common

SYMS = ["gA", "gB", "D_80001000", "gC", "gD", "gE", "gF"]
TYPES = ["u16", "u8", "s16", "s8", "char", "short", "unsigned char", "signed short", "u32", "volatile u16", "unsigned int"]


def asm(rng, syms):
    out = [rng.choice(["glabel func", ".set noreorder", "", "  .L80000010:"])]
    for sym in syms:
        op = rng.choice(["lhu", "lbu", "lhu", "lbu", "lw", "lh"])
        reg = rng.choice(["$v0", "$a0", "$t3"])
        out.append(f"/* 0 1 */ {rng.choice(['lui', 'lui'])} $a1, %hi({sym})" if rng.random() < .3 else "")
        out.append(f"{rng.choice(['', '  '])}{op} {reg}, %lo({sym})({rng.choice(['$at', '$v0'])})")
        if rng.random() < .15:
            out.append(rng.choice([".L1:", "", "  ", "glabel x"]))
        full = 0xFFFF if op == "lhu" else 0xFF
        if rng.random() < .15:
            full = rng.choice([0xFF, 0xFFFF, 0xF])
        val = rng.choice(["010", "0", "00"] if rng.random() < .04 else [str(full), hex(full), hex(full).upper().replace("0X", "0x")])
        reg2 = reg if rng.random() < .9 else "$a3"
        out.append(f"{rng.choice(['andi', 'andi', 'ori'])} {rng.choice(['$v0', reg])}, ${reg2[1:]}, {val}")
    return "\n".join(out) + rng.choice(["", "\n"])


def variants(rng):
    syms = rng.sample(SYMS, rng.randint(1, 6))
    decls = []
    for s in syms:
        if rng.random() < .8:
            decls.append(f"{rng.choice(['', '  ', ''])}extern {rng.choice(TYPES)} {s};")
    rng.shuffle(decls)
    pre = "\n".join(decls)
    if rng.random() < .1:
        pre = "/*\nextern u16 gA;\n*/" + pre
    src = f"{pre}\nvoid fn(void) {{\n    if (gA != 5) {{ g(); }}\n}}\n"
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    a = asm(rng, syms) if rng.random() < .93 else ""
    return [src, rng.choice(["fn"] * 9 + ["zz"]), a]


FUNCTIONS = {"remask_volatile.variants": variants}
