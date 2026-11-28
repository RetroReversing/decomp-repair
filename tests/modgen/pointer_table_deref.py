"""Generators for pointer_table_deref (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func

SYMS = ["D_TABLE", "D_80123400", "gRecs"]


def asm_text(rng, syms):
    lines = []
    for sym, offs in syms:
        reg = rng.choice(["a0", "v0", "t1"])
        pre = rng.choice(["", "/* 10 80001000 3C048012 */ "])
        lines.append(f"{pre}lw ${reg}, %lo({sym})(${reg})")
        for off in offs:
            op = rng.choice(["sh", "lw", "lbu", "sb", "lwc1", "lh"])
            o = rng.choice([hex(off), str(off), hex(off).upper().replace("0X", "0x")]) if rng.random() < .995 else "010"
            lines.append(f"{pre}{op} $v1, {o}(${reg})")
            if rng.random() < .15:
                lines.append(f"addu ${reg}, $v1, $zero" if rng.random() < .5 else "jal func_80001000")
            if rng.random() < .1:
                lines.append(f"lw $v1, 4(${reg}) /* c */")
        if rng.random() < .3:
            lines.append("jal func_80002000")
    return "\n".join(lines)


def variants(rng):
    syms = []
    stmts = []
    header = []
    for _ in range(rng.randint(1, 2)):
        sym = rng.choice(SYMS)
        offs = rng.sample([0xA, 0x4, 0x10, 0x20, 0xC], rng.randint(1, 3))
        syms.append((sym, offs))
        if rng.random() < .9:
            header.append(f"extern {rng.choice(['u8', 's8', 'char', 'u32', 'u8 *'])} {sym}" + rng.choice(["[]", "[100]", " [4]", ""]) + ";")
        for _ in range(rng.randint(1, 3)):
            off = rng.choice([0xA, 0x4, 0x10, 0x30, 0xC])
            n = rng.choice([hex(off), str(off), hex(off).upper().replace("0X", "0x")])
            idx = rng.choice([f"{sym} + idx * 100 + {n}", f"{sym} + {n}", f"({sym} + idx * 100) + {n}", f"{sym} + idx * 100 + {n} + 1", f"{sym} + a + b + {n}",
                              f"idx + {n}", f"{sym}+idx*4+{n}", f"{sym} + (idx + 1) * 4 + {n}"])
            ty = rng.choice(["s16", "u8", "s32", "struct Foo", "unsigned int"])
            form = rng.choice([f"*({ty} *)({idx})", f"*(({ty} *)({idx}))", f"*(({ty} *) ({idx}))", f"* ({ty} *)({idx})", f"*({ty} *) ({idx})", f"*(({ty} *)({idx}) )"])
            stmts.append(rng.choice([f"{form} = x;", f"y = {form};", f"y = {form} + {form};", f"foo({form});"]))
    if rng.random() < .1:
        stmts.append(common.c_text(rng, 2))
    src = func(rng, "    " + "\n    ".join(stmts))
    hdr = "\n".join(header)
    asm = asm_text(rng, syms) if rng.random() < .93 else rng.choice(["", None])
    nm = "func_80001234" if rng.random() < .95 else "x"
    if rng.random() < .5:
        return [hdr + "\n" + src, nm, asm, ""]
    return [src, nm, asm, hdr]


def terms(rng):
    parts = []
    for _ in range(rng.randint(1, 4)):
        parts.append(rng.choice(["a", "D_X", "(a + b)", "(i * 4)", "0xA", "x++", "y += 1", "(a)", "arr[1 + 2]", "5"]))
    t = rng.choice([" + ", "+", " +  "]).join(parts)
    if rng.random() < .3:
        t = f"({t})"
    if rng.random() < .1:
        t = "+" + t
    return [t]


FUNCTIONS = {
    "pointer_table_deref.variants": variants,
    "pointer_table_deref._terms": terms,
}
