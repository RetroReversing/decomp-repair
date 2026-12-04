"""Generators for measured_after_call_reload (tests/module_diff.py): `void f(void)` with the m2c pair of M2C_FIELD statements, the 14-instruction
target (lui/lw pointer, call, reload through the same pointer, store, return) with real machine words, and a symbol -> address table
(WRAPPERS passes its `.get`)."""
from decomprepair.measured_after_call_reload import variants as _variants

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr) + (offset)))\n"


def word(op, rs, rt, imm):
    return f"{(op << 26 | rs << 21 | rt << 16 | (imm & 0xFFFF)):08X}"


def hilo(address):
    return ((address + 0x8000) >> 16) & 0xFFFF, address & 0xFFFF


def args(rng):
    root = rng.choice(["D_80100000", "gRoot", "base"])
    rbase = rng.choice([0x80100000, 0x80200000])
    ptr = rng.choice([4, 8, 0x10, 0x20])
    dest = rng.choice([0x40, 0x44, 0x80])
    link = rng.choice([0, 4, 0x10, 0x24])
    call = rng.choice(["func_80001000", "osDestroyThread"])
    pointer, dst = rbase + ptr, rbase + dest
    rname = rng.choice(["gPtr", "D_80100008", "tbl"])
    roff = rng.choice([0, 0, 4])
    wname = rng.choice(["gOut", "D_80100040", "tbl2"])
    woff = rng.choice([0, 0, 4])
    resolve = {root: rbase, rname: pointer - roff, wname: dst - woff}
    if rng.random() < .1:
        resolve[rng.choice(list(resolve))] += rng.choice([4, 8, 1])
    if rng.random() < .05:
        resolve.pop(rng.choice(list(resolve)))
    frame = rng.choice([24, 32, 0x18])
    slot = rng.choice([20, 28, 0x14])
    rs = f"{rname}" + (f" + {roff}" if roff else "")
    ws = f"{wname}" + (f" + {woff}" if woff else "")
    hi, lo = hilo(pointer)
    whi, wlo = hilo(dst)
    if rng.random() < .05:
        hi += 1
    items = [
        (word(15, 0, 5, hi), f"lui $a1, %hi({rs})"),
        (word(35, 5, 5, lo), f"lw $a1, %lo({rs})($a1)"),
        (word(9, 29, 29, -frame), f"addiu $sp, $sp, -{frame if rng.random() < .8 else hex(frame)}"),
        (word(43, 29, 31, slot), f"sw $ra, {slot}($sp)"),
        ("0C000400", f"jal {call}"),
        (word(35, 5, 4, link), f"lw $a0, {link}($a1)"),
        (word(15, 0, 2, hi), f"lui $v0, %hi({rs})"),
        (word(35, 2, 2, lo), f"lw $v0, %lo({rs})($v0)"),
        (word(35, 2, 2, link), f"lw $v0, {link}($v0)"),
        (word(15, 0, 1, whi), f"lui $at, %hi({ws})"),
        (word(43, 1, 2, wlo), f"sw $v0, %lo({ws})($at)"),
        (word(35, 29, 31, slot), f"lw $ra, {slot}($sp)"),
        ("03E00008", "jr $ra"),
        (word(9, 29, 29, frame), f"addiu $sp, $sp, {frame}"),
    ]
    r = rng.random()
    if r < .04:
        items.pop(rng.randrange(len(items)))
    elif r < .08:
        items.insert(rng.randrange(len(items)), ("00000000", "nop"))
    asm = "".join(f"/* {4 * i:X} {0x80001000 + 4 * i:08X} {w} */  {t}\n" for i, (w, t) in enumerate(items))
    if rng.random() < .1:
        asm = asm.replace("$a1", "$5", 2)
    f = f"M2C_FIELD(M2C_FIELD(&{root}, void **, {ptr if rng.random() < .8 else hex(ptr)}), s32 *, {link})"
    s1 = f"M2C_FIELD(&{root}, s32 *, {dest}) = (s32) {f};"
    s2 = f"{call}({f}, M2C_FIELD(&{root}, void **, {ptr}));"
    if rng.random() < .05:
        s1, s2 = s2, s1
    sig = rng.choice(["void NAME(void)"] * 18 + ["s32 NAME(void)", "void NAME(s32 a)"])
    src = rng.choice([DEFINE] * 14 + ["", "#define M2C_FIELD(a, b, c) 0\n"]) + sig.replace("NAME", "func_80001234") + " {\n    " + s1 + "\n    " + s2 + "\n}" + rng.choice([""] * 9 + ["\n"])
    r = rng.random()
    if r < .04:
        src = src.replace("{\n", "{\n    /* c */\n", 1)
    elif r < .08:
        src = f"#define {call} x\n" + src
    elif r < .1:
        src = f"extern void *D_{pointer:08X};\n" + src
    header = "" if rng.random() < .95 else "#undef M2C_FIELD\n"
    if rng.random() < .8:
        resolve[f"D_{pointer:08X}"] = pointer
    if rng.random() < .08:
        resolve = None
    return [src, "func_80001234" if rng.random() < .97 else "g", header, asm, resolve]


def _run(source, name, header, asm, resolve):
    return _variants(source, name, header, asm, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_after_call_reload.variants": args}
WRAPPERS = {"measured_after_call_reload.variants": _run}
