"""Generators for relocated_pointer_reloads (tests/module_diff.py): two `M2C_FIELD(&sym, void **, off)` reads, the measured `lw $v0, %lo(sym)($v0)` /
`lw $v0, 0($v1)` rows, `lui/lw` assembly with real machine words and a symbol -> address dict (WRAPPERS passes its `.get`)."""
from decomprepair.relocated_pointer_reloads import variants as _variants

from .wave3_m_common import func

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr) + (offset)))\n"
SYMS = ["gHook", "D_80001000", "tbl"]


def word(op, rs, rt, imm):
    return f"{(op << 26 | rs << 21 | rt << 16 | (imm & 0xFFFF)):08X}"


def asm_for(rng, sym, off, address, reg, bad):
    n = int(reg[1:]) if reg[1:].isdigit() else {"$v0": 2, "$v1": 3, "$a0": 4, "$t0": 8}[reg]
    hi = (address + 0x8000) >> 16
    lo = address & 0xFFFF
    suffix = "" if off == 0 else f" + {off}"
    out, at = [], 0

    def add(w, text):
        nonlocal at
        out.append(f"/* {at:X} {0x80000000 + at:08X} {w} */  {text}")
        at += 4
    for k in range(2):
        add(word(15, 0, n, hi + (1 if bad and k == 1 else 0)), f"lui {reg}, %hi({sym}{suffix})")
        add(word(35, n, n, lo), f"lw {reg}, %lo({sym}{suffix})({reg})")
        if rng.random() < .3:
            add("00000000", "nop")
    return "\n".join(out) + "\n"


def args(rng):
    sym = rng.choice(SYMS)
    off = rng.choice([0, 4, 8, 0x10])
    base = rng.choice([0x80001000, 0x8000F000, 0x80123450])
    address = base + off
    reg = rng.choice(["$v0", "$v0", "$a0", "$t0"])
    scratch = rng.choice(["$v1", "$v1", "$a1"])
    alias = f"D_{address:08X}"
    tgt = rng.choice(["gPtr", "D_80002000"])
    resolve = {sym: base, alias: address, tgt: address if rng.random() < .93 else address + 4}
    if rng.random() < .1:
        resolve[alias] = address + 4
    if rng.random() < .05:
        del resolve[sym]
    offs = rng.choice([str(off), hex(off), f"{off}u"])
    field = f"M2C_FIELD(&{sym}, void **, {offs})"
    body = [f"x = {field};", f"y = {field};"]
    if rng.random() < .1:
        body.append(f"z = {field};")
    if rng.random() < .1:
        body.pop()
    src = rng.choice([DEFINE] * 9 + [""]) + func(rng, "\n".join("    " + b for b in body))
    if rng.random() < .05:
        src = f"extern void *{alias};\n" + src
    rows = []
    mark = rng.choice(["-", "<", ">"])
    for _ in range(2):
        rows.append([mark, f"lw {reg}, %lo({tgt})({reg})", f"lw {reg}, 0({scratch})"])
    if rng.random() < .93:
        rows.append(["+", "nop", f"lui {scratch}, %hi({tgt})"])
        rows.append(["+", "nop", f"addiu {scratch}, {scratch}, %lo({tgt})"])
    if rng.random() < .05:
        rows.pop(0)
    if rng.random() < .5:
        rows += [["-", "lhu $a2, 4($v0)", "x"], [" ", "subu $a0, $a1, $a2", "subu $a0, $a1, $a2"], ["-", "sw $a0, 8($sp)", "y"], ["+", "z", "lhu $a2, 4($v0)"]]
        if rng.random() < .3:
            rows[-2][1] = "addu $a0, $a1, $a2"
    asm = asm_for(rng, sym, off, address, reg, rng.random() < .05)
    return [src, "func_80001234" if rng.random() < .97 else "g", "", rows, asm, None if rng.random() < .05 else resolve,
            rng.choice([[], [], ["-O2"], ["-fstrict-aliasing"]])]


def _run(source, name, header, rows, asm, resolve, flags):
    return _variants(source, name, header, rows, asm, None if resolve is None else resolve.get, tuple(flags))


FUNCTIONS = {"relocated_pointer_reloads.variants": args}
WRAPPERS = {"relocated_pointer_reloads.variants": _run}
