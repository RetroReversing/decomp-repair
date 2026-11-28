"""Generators for measured_slot_flip_copy (tests/module_diff.py): the slot flip then indexed copy. `resolve` is a name -> address table
(a dict on the wire); the WRAPPER hands its `.get` to the Python's keyword-only `resolve`."""

TARGET = ["lui $a0, %hi({sym})", "addiu $a0, $a0, %lo({sym})", "lw $v1, ($a0)", "addiu $v0, $zero, 1", "subu $v0, $v0, $v1", "sw $v0, ($a0)",
          "lui $v0, %hi({sym})", "lw $v0, %lo({sym})($v0)", "sll $v0, $v0, 2", "addu $v1, $a0, $v0", "lw $v1, -{src}($v1)",
          "addiu $a0, $a0, -{dest}", "addu $v0, $v0, $a0"]


def source(rng, ptr, base, off, index, addr, dest, src, tweak):
    body = (f"    {ptr} = (char *)&{base} + {off};\n    M2C_FIELD(&{base}, s32 *, {off}) = (s32) (1 - M2C_FIELD(&{base}, s32 *, {off}));\n"
            f"    {index} = M2C_FIELD(&{base}, s32 *, {off}) * 4;\n    {addr} = (char *)({index} + ({ptr} - {dest}));\n"
            f"    *(s32 *)({addr}) = M2C_FIELD(({ptr} + {index}), s32 *, -{src});\n")
    decls = f"    void *{ptr};\n    s32 {index};\n    char *{addr};\n"
    if tweak == 1:
        decls = decls.replace(f"void *{ptr}", f"char *{ptr}")
    elif tweak == 2:
        body += f"    use({ptr});\n"
    elif tweak == 3:
        body = body.replace("(s32) (1", "/* c */ (s32) (1", 1)
    elif tweak == 4:
        decls = decls.replace(f"s32 {index}", f"u8 {index}")
    elif tweak == 5:
        decls = "    volatile int v;\n" + decls
    return "void example(void) {\n" + decls + body + "}\n"


def variants(rng):
    sym = rng.choice(["slot", "D_80001020", "gSlot"])
    base = rng.choice(["base", "gBase"])
    ptr, index, addr = rng.sample(["p", "i", "a", "q", "idx"], 3)
    off = rng.choice(["0x20", "32", "0x20", "0X20"] if rng.random() < .1 else ["0x20", "32"])
    src = rng.choice(["0x8", "8", "0x10"])
    dest = rng.choice(["0x4", "4", "0x10"])
    tweak = rng.choice([0] * 12 + [1, 2, 3, 4, 5])
    src_code = source(rng, ptr, base, off, index, addr, dest, src, tweak)
    target = [t.format(sym=sym, src=src, dest=dest) for t in TARGET]
    r = rng.random()
    if r < .06:
        target[10] = target[10].replace(src, "0x18")
    elif r < .1:
        target[11] = target[11].replace(dest, "0x18")
    elif r < .14:
        target[7] = target[7].replace(sym, "other")
    elif r < .17:
        target = target[:5]
    cand = [] if rng.random() > .08 else target
    rows = [("r", t, "") for t in target]
    if cand:
        rows = [("r", t, c) for t, c in zip(target, cand)]
    if rng.random() < .1:
        rows = [(m, a.replace(" ", "  "), b) for m, a, b in rows]
    table = {base: 0x1000, sym: 0x1020}
    q = rng.random()
    if q < .07:
        table = None
    elif q < .14:
        table = {base: 0x1000}
    elif q < .2:
        table[sym] = 0x1021
    header = rng.choice(["", "", "", f"extern int {sym};", "int __repair_slot_value;"])
    return [src_code, rng.choice(["example"] * 9 + ["other"]), header, rows, table]


def python(source, name, header, rows, table):
    from decomprepair.measured_slot_flip_copy import variants as v
    return v(source, name, header, rows, resolve=None if table is None else table.get)


WRAPPERS = {"measured_slot_flip_copy.variants": python}
FUNCTIONS = {"measured_slot_flip_copy.variants": variants}
