"""Generators for sdk_io_repairs (tests/module_diff.py)."""
from . import common
from .wave3_m_common import func


def word(op, rs, rt, imm):
    return (op << 26) | (rs << 21) | (rt << 16) | (imm & 0xFFFF)


def listing(words, rng):
    out = []
    for i, w in enumerate(words):
        sp = rng.choice([" ", "  ", ""]) if False else " "
        fmt = rng.choice(["{:08X}", "{:08x}"])
        out.append(f"/* {i * 4:X} {0x80000000 + i * 4:X} {fmt.format(w)}{sp}*/ nop")
    return "\n".join(out)


def make_asm(rng, targets):
    words = []
    for hi, lo, op, reg in targets:
        words.append(word(15, 0, reg, hi))
        if rng.random() < .2:
            words.append(word(rng.choice([0, 9, 13]), 0, rng.randint(1, 8), 1))
        words.append(word(op, reg, rng.choice([8, 9, 16, 17, 22]), lo))
    if rng.random() < .3:
        words.append(word(43, 29, 17, 8))
    if rng.random() < .3:
        words += [word(34, 4, 5, 0), word(38, 4, 5, 3)] * rng.randint(1, 4)
    if rng.random() < .1:
        words.append(word(rng.choice([0, 5]), 0, 0, 0))
    return listing(words, rng)


def variants(rng):
    targets, header = [], []
    syms = []
    for _ in range(rng.randint(1, 3)):
        hi = rng.choice([0xA404, 0xA430, 0xA460, 0x8404])
        lo = rng.choice([0x10, 0x18, 0x4, 0xFFF8])
        op = rng.choice([35, 43, 32, 33, 36, 37, 40, 41, 15])
        reg = rng.choice([4, 8, 9])
        targets.append((hi, lo, op, reg))
        addr = (hi << 16) + (lo if lo < 0x8000 else lo - 0x10000)
        if rng.random() < .85:
            width = {35: 4, 43: 4, 32: 1, 36: 1, 40: 1, 33: 2, 37: 2, 41: 2}.get(op, 4)
            typ = rng.choice({1: ["volatile u8", "volatile unsigned char", "vu8"], 2: ["volatile u16", "volatile  short", "vu16"], 4: ["volatile u32", "vu32", "volatile int", "volatile unsigned  int"]}[width]) if rng.random() < .85 else "volatile u32"
            sym = f"D_{addr & 0xFFFFFFFF:08X}"
            if rng.random() < .2:
                sym = sym.lower().replace("d_", "D_")
            header.append(f"extern {typ} {sym};")
            syms.append((sym, typ, addr & 0xFFFFFFFF))
    lines = []
    for sym, typ, addr in syms:
        r = rng.random()
        if r < .35:
            lines.append(f"x = {sym};")
        elif r < .6:
            lines.append(f"{sym} = 3;")
        elif r < .75:
            lines.append(f"p = &{sym};")
        elif r < .9:
            lines.append(f"y = *({typ.replace('vu32', 'volatile unsigned int').replace('vu8', 'volatile unsigned char').replace('vu16', 'volatile unsigned short')} *)0x{addr:08X};")
        else:
            lines.append(f"{sym} = {sym} + {sym};")
    decls = []
    for _ in range(rng.randint(0, 3)):
        q = rng.choice(["", "", "volatile ", "register "])
        t = rng.choice(["u32", "s32", "int", "unsigned int", "unsigned  int"])
        v = rng.choice(["v0", "status", "x", "y"])
        decls.append(f"{q}{t} {v};")
        lines.append(rng.choice([f"{v} = IO_READ(D_1);", f"{v} = *(volatile u32 *)0x1234;", f"{v} = D_A4040010;", f"{v} = 3;", f"p = &{v};"]))
    if rng.random() < .3:
        decls.append("Rec rec;")
        lines.append("rec.a = q[0]; rec.b = q[1]; rec.c = q[2]; rec.d = q[3];" if rng.random() < .8 else "rec.a = q[0]; rec.b = q[0]; rec.c = q[0]; rec.d = q[0];")
        header.append(rng.choice(["typedef struct { u8 a; u8 b; u8 c; u8 d; } Rec;", "typedef struct { u8 a; u8 b; u8 c; u8 d; s32 z; } Rec;", "typedef struct { char a; unsigned char b; u8 c; s8 d; u8 e; u8 f; u8 g; u8 h; } Rec;"]))
        decls.append("u8 *q;")
    if rng.random() < .1:
        lines.append(common.c_text(rng, 1))
    body = "    " + "\n    ".join(decls + lines)
    src = func(rng, body)
    hdr = "\n".join(header)
    asm = make_asm(rng, targets)
    if rng.random() < .05:
        asm = ""
    if rng.random() < .5:
        return [hdr + "\n" + src, "func_80001234", "mips" if rng.random() < .93 else rng.choice(["arm", None]), asm, ""]
    return [src, "func_80001234" if rng.random() < .95 else "x", "mips", asm, hdr]


def hints(rng):
    asm = make_asm(rng, [(0xA404, 0x10, rng.choice([35, 43]), 8) for _ in range(rng.randint(0, 3))]) if rng.random() < .85 else ""
    rows = []
    for _ in range(rng.randint(0, 5)):
        a = rng.choice(["addiu $a0, $zero, 0x10", "addiu $t1,  $zero, -5", "addiu $a0, $zero, 16", "lw $a0, 0($a1)", "beq $a0, $a1, .L1", "b .L2", "bnez $a0, .L", "addiu $a0, $zero, 0x10"])
        b = rng.choice(["addiu $a0, $zero, 0x10", "addiu $t1, $zero, -5", "addiu $a0, $zero, 0x11", "addiu $a0, $zero, 17", "", "bne $a0, $a1, .L1", "bgez $a0, .L"])
        mark = rng.choice([" ", "|", "<", ">", "r", "<", ">"])
        row = [mark, a, b] if rng.random() < .93 else [mark, a]
        rows.append(row)
    return ["", asm, rows if rng.random() < .93 else None]


FUNCTIONS = {
    "sdk_io_repairs.variants": variants,
    "sdk_io_repairs.hints": hints,
    "sdk_io_repairs.instructions": lambda rng: [make_asm(rng, [(0xA404, 0x10, 35, 8)] * rng.randint(0, 2)) if rng.random() < .9 else None],
    "sdk_io_repairs.accesses": lambda rng: [make_asm(rng, [(rng.choice([0xA404, 0x8000, 0xBFFF, 0xC000]), rng.choice([0, 0x10, 0xFFF0, 0x7FFC]), rng.choice([35, 43, 40, 32, 15, 3]), rng.choice([4, 8])) for _ in range(rng.randint(0, 3))])],
    "sdk_io_repairs.io_target": lambda rng: [make_asm(rng, [(0xA404, 0x10, 35, 8)] * rng.randint(0, 3))],
}
