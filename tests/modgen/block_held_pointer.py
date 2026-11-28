"""Generators for block_held_pointer (tests/module_diff.py): extern scalar globals used in blocks, plus assembly that holds
their address in a temporary register and loads through it at offset 0 twice."""
from . import common

SYMS = ["D_80001000", "D_80002000", "gFlag", "gCount"]


def asm(rng, syms):
    lines = []
    for sym in syms:
        reg = rng.choice(["a0", "v0", "a1", "a0", "v0", "a1", "s0", "sp", "t0"])
        lines.append(rng.choice(["lui ${r}, %hi({s})", "/* 0 80000000 3C048001 */  lui ${r}, %hi({s})"]).format(r=reg, s=sym))
        lines.append(rng.choice(["addiu ${r}, ${r}, %lo({s})", "/* 4 80000004 24840000 */  addiu ${r}, ${r}, %lo({s})"]).format(r=reg, s=sym))
        for _ in range(rng.randint(2, 6)):
            lines.append(rng.choice([f"lb $v0, 0x0(${reg})", f"lbu $v1, 0(${reg})", f"sb $v0, (${reg})", f"lb $v0, 0x0(${reg})", f"lbu $v1, 0(${reg})", f"sb $v0, (${reg})", f"lb $v0, 0x0(${reg})", f"lbu $v1, 0(${reg})", f"sb $v0, (${reg})", f"lw $t1, 4(${reg})",
                                      "nop", "addu $v0, $v0, $v1", "nop", "nop", f"jal func_80003000", f"addiu ${reg}, $zero, 1", f".L1:", f"lh $a2, 0x0(${reg}) /* x */"]))
    return "\n".join(lines) + "\n"


def stmt(rng, sym):
    return rng.choice([f"x = {sym};", f"{sym} = x + 1;", f"if ({sym} == 0) {{ y = {sym}; }}", f"{sym} += 2;", f"x = {sym};", f"{sym} = 7;", f"{sym} += 2;", "z++;", f"f(&{sym});", f"p = {sym}.f;",
                       "int k = 3;", f"label: {sym} = 0;", "case 3: y = 1;"])


def block(rng, syms, depth=0):
    parts = []
    for _ in range(rng.randint(1, 4)):
        if depth < 2 and rng.random() < .3:
            parts.append("    if (c) {\n" + block(rng, syms, depth + 1) + "\n    }" + rng.choice(["", " else { y = 2; }"]))
        else:
            parts.append("    " + stmt(rng, rng.choice(syms)))
    return "\n".join(parts)


def variants(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    decls = []
    for s in syms:
        t = rng.choice(["s8", "u8", "s32", "unsigned char", "s16", "s8", "u8", "volatile"])
        decls.append(rng.choice([f"extern {t} {s};"] * 12 + [f"extern {t} {s}[4];", f"{t} {s};"]))
    src = "\n".join(decls) + "\nvoid func_80001000(void) {\n" + block(rng, syms) + "\n}\n"
    if rng.random() < .1:
        src += common.c_text(rng, 5)
    return [src, rng.choice(["func_80001000"] * 9 + ["missing"]), rng.choice([asm(rng, syms), asm(rng, syms), ""])]


FUNCTIONS = {"block_held_pointer.variants": variants}
