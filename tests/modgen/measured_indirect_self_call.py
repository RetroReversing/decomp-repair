"""Generators for measured_indirect_self_call (tests/module_diff.py): `M2C_FIELD(&base, M2C_UNK (**)(M2C_UNK), off)(M2C_FIELD(...));` calls, the
`lui/lw $a0 ... jalr $a0` assembly with real machine words in its listing comments, and the measured rows. `resolve` is a dict of symbol -> address
(WRAPPERS passes its `.get`)."""
from decomprepair.measured_indirect_self_call import variants as _variants

from .wave3_m_common import func

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr) + (offset)))\n"
BASES = ["D_80001000", "gHook", "tbl"]


def word(op, rs, rt, imm):
    return f"{(op << 26 | rs << 21 | rt << 16 | (imm & 0xFFFF)):08X}"


def lines(rng, base, off, address, bad):
    hi = (address + 0x8000) >> 16
    lo = address & 0xFFFF
    if bad:
        hi += 1
    suffix = "" if off == 0 else f" + {off}"
    asm = []
    at = 0

    def add(w, text):
        nonlocal at
        asm.append(f"/* {at:X} {0x80000000 + at:08X} {w} */  {text}")
        at += 4
    for _ in range(rng.choice([0, 0, 1])):
        add(word(9, 29, 29, -24), "addiu $sp, $sp, -24")
    add(word(15, 0, 4, hi), f"lui $a0, %hi({base}{suffix})")
    add(word(35, 4, 4, lo), f"lw $a0, %lo({base}{suffix})($a0)")
    for _ in range(rng.choice([0, 0, 1, 2])):
        add(rng.choice(["3C018001", "AFB00010", "AC220000", "00000000"]), rng.choice(["lui $at, %hi(x)", "sw $s0, 0x10($sp)", "sw $v0, 0($at)"]) )
    if rng.random() < .1:
        add(word(15, 0, 1, 1), "lui $at, 1")
    add("0080F809", rng.choice(["jalr $a0"] * 9 + ["jalr $a1"]))
    add("00000000", rng.choice(["nop", "nop"]) )
    return "\n".join(asm) + "\n"


def args(rng):
    base = rng.choice(BASES)
    off = rng.choice([0, 4, 8, 0x10, 36])
    address = rng.choice([0x80001000, 0x8000F000, 0x80123456]) + off
    resolve = {b: rng.choice([0x80001000, 0x8000F000, 0x80123456]) for b in BASES}
    resolve[base] = address - off if rng.random() < .85 else address
    asm = lines(rng, base, off, address, rng.random() < .04)
    offs = rng.choice([str(off), hex(off), f"{off}u"])
    field = f"M2C_FIELD(&{base}, M2C_UNK (**)(M2C_UNK), {offs})"
    call = f"{field}({field});"
    body = [call]
    if rng.random() < .2:
        body.insert(0, rng.choice(["x = 1;", "if (y) " + call.replace(";", ""), "lbl: " + call]))
    if rng.random() < .15:
        body.append(call)
    src = rng.choice([DEFINE] * 14 + ["#define M2C_FIELD(a, b, c) 0\n", ""]) + func(rng, "\n".join("    " + b for b in body))
    if rng.random() < .05:
        src = "#undef M2C_FIELD\n" + src
    if rng.random() < .05:
        src = f"#define {base} 1\n" + src
    rows = []
    if rng.random() < .9:
        rows.append([rng.choice(["-", "<", ">"]), "nop", rng.choice(["move $a0, $v0", "move $a0, $s1", "move $a1, $v0", "addu $a0, $v0, $v1"])])
    rows.append([" ", "jr $ra", "jr $ra"])
    if rng.random() < .1:
        resolve = None if rng.random() < .5 else resolve
    return [src, "func_80001234" if rng.random() < .97 else "g", "", rows, asm, resolve]


def _run(source, name, header, rows, asm, resolve):
    return _variants(source, name, header, rows, asm, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_indirect_self_call.variants": args}
WRAPPERS = {"measured_indirect_self_call.variants": _run}
