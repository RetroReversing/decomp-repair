"""Generators for held_symbol_store_pointer (tests/module_diff.py)."""
from . import common

NAMES = ["func_80001000", "menu_input", "f"]
SYMS = ["D_80100020", "D_8010000A", "gTab", "lbl_80100100", "D_00000010", "D_80100030"]
OFFS = ["0x16", "0x4", "-0x8", "8", "0", "0x0A", "-4", "0x10", "0x16", "0x4", "-0x8", "8", "0x0A", "-4", "0x10", "00", "012"] + ["16", "4"] * 3


def asm(rng):
    lines = []
    regs = ["$v0", "$v1", "$t0", "$a1"]
    for sym in rng.sample(SYMS, rng.randint(1, 3)):
        reg = rng.choice(regs)
        lines.append(f"/* 1 2 */ lui {reg}, %hi({sym})")
        lines.append(f"addiu {reg}, {rng.choice(regs)}, %lo({sym})")
        for _ in range(rng.randint(1, 4)):
            op = rng.choice(["sb", "sh", "sw", "sb"])
            off = rng.choice(OFFS + [""] * 4)
            r = reg if rng.random() < .9 else rng.choice(regs)
            lines.append(f"{op} {rng.choice(['$zero', '$v1', '$t1'])}, {off}({r})")
            if rng.random() < .15:
                lines.append(rng.choice(["jal func_8000", "glabel x", ".L1:", f"addu {reg}, $a0, $a1", f"lw {reg}, 4($sp)", "nop", "beqz $v0, .L2", "jr $ra"]))
    return "\n".join(lines)


def hexn(rng, n):
    return rng.choice([f"0x{n:X}", f"0x{n:x}", str(n), f"0x{n:04X}"])


def source(rng, name, asm_text):
    stmts = []
    for _ in range(rng.randint(1, 4)):
        sym = rng.choice(SYMS)
        v = rng.choice(["0", "0x10", "x", "-1", "- y", "v1"])
        kind = rng.random()
        if kind < .5:
            off = rng.choice([0x16, 4, 8, 10, 0x10])
            neg = rng.random() < .4
            sign = "-" if neg else "+"
            ptr = rng.choice([f"*(s16 *)(&{sym} {sign} {hexn(rng, off)})", f"*(u8 *) (&{sym}{sign}{off})", f"*((s32 *)&{sym} {sign} {off})"])
            second = f"{ptr} = {rng.choice(['0x10', 'z', '3'])};"
        else:
            if sym.startswith(("D_", "lbl_")) and len(sym) >= 10:
                base = int(sym.split("_")[1], 16)
                off = rng.choice([4, 8, 10, 0x10, -4, -8, 0x16])
                other = rng.choice(["D_", "lbl_"]) + rng.choice([f"{base + off:08X}", f"{base + off:08x}"]) if base + off >= 0 else "D_9"
            else:
                other = "D_80100022"
            second = f"{other} = {rng.choice(['0x10', 'z', '-3'])};"
        sep = rng.choice([" ", "\n  ", ""])
        stmts.append(f"{sym} = {v};{sep}{second}")
        if rng.random() < .3:
            stmts.append(rng.choice(["x = 1;", "if (a) { y = 2; }", "p = 0;", "/* c */"]))
    body = "\n  ".join(stmts)
    return "void %s(void) {\n  %s\n}\n" % (name, body)


def aligned(rng, name):
    """An asm holding a symbol and a source with the two stores the asm has, so the repair fires."""
    sym = rng.choice(SYMS)
    offs = rng.sample([4, 8, 0x10, 0x16, -4, -8, 0x0A], rng.randint(1, 2))
    lines = [f"lui $v0, %hi({sym})", f"addiu $v0, $v1, %lo({sym})", f"sb $zero, 0($v0)"]
    for o in offs:
        lines.append(f"{rng.choice(['sh', 'sw', 'sb'])} $v1, {rng.choice([hex(o), str(o)])}($v0)")
    stmts = []
    for _ in range(rng.randint(1, 3)):
        o = rng.choice(offs + ([8] if rng.random() < .2 else []))
        v = rng.choice(["0", "0x10", "x", "-1", "- y"])
        sign, size = ("-", -o) if o < 0 else ("+", o)
        form = rng.random()
        if form < .5:
            second = f"*(s16 *)(&{sym} {sign} {rng.choice([hex(size), str(size), hex(size).upper().replace('0X', '0x')])}) = {rng.choice(['0x10', 'z', '3'])};"
        elif sym[:2] in ("D_", "lb") and sym[-8:].isalnum() and sym != "gTab":
            base = int(sym[-8:], 16)
            second = f"{rng.choice(['D_', 'lbl_'])}{base + o:08X} = {rng.choice(['0x10', 'z', '-3'])};"
        else:
            second = f"*(u8 *)(&{sym} {sign} {size}) = 1;"
        stmts.append(rng.choice(["x = 1;", "if (a) {", "}", "{", ";"]) if rng.random() < .3 else "")
        stmts.append(f"{sym} = {v};{rng.choice([' ', chr(10) + '  '])}{second}")
    body = "\n  ".join(s for s in stmts if s)
    if rng.random() < .1:
        body += " p = 1; held = 2; held_ptr = 3;"
    return "void %s(void) {\n  %s\n}\n" % (name, body), "\n".join(lines)


def variants(rng):
    name = rng.choice(NAMES)
    if rng.random() < .75:
        src, a = aligned(rng, name)
        if rng.random() < .1:
            src = src.replace("x = 1;", "p = 1;")
        return [src, name, a]
    a = asm(rng)
    src = source(rng, name if rng.random() < .95 else "other", a)
    args = [src, name]
    r = rng.random()
    if r < .93:
        args.append(a)
    elif r < .97:
        args.append("")
    return args


def stores(rng):
    return [asm(rng)]


FUNCTIONS = {"held_symbol_store_pointer.variants": variants, "held_symbol_store_pointer.held_stores": stores}
