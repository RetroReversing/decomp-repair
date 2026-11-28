"""Generators for symbol_stack_block_copy: m2c stack locals copied piecewise from a symbol with M2C_FIELD."""

TYPES = {"s32": 4, "s16": 2, "s8": 1, "u8": 1, "f32": 4, "u16": 2}


def args(rng):
    syms = [rng.choice(["D_80001000", "D_X", "name_str"])]
    if rng.random() < .3:
        syms.append("D_Y")
    base = rng.choice([0x20, 0x20, 0x18, 0x30])
    decls, stmts, slot = [], [], base
    for sym in syms:
        off, first = 0, True
        start = slot
        words = rng.randint(0, 3)
        pieces = [("s32", 4)] * words + ([("s16", 2)] if rng.random() < .7 else []) + ([("s8", 1)] if rng.random() < .7 else [])
        if rng.random() < .1:
            pieces = [(rng.choice(list(TYPES)), 0) for _ in range(rng.randint(1, 3))]
            pieces = [(t, TYPES[t]) for t, _ in pieces]
        arr = words >= 2 and rng.random() < .8
        if arr:
            decls.append(f"    s32 sp{start:X}[{words}];\n")
        for k, (t, w) in enumerate(pieces):
            cur = start + off
            if arr and k < words:
                if k == 0:
                    pass
                stmts.append(f"    sp{start:X}[{k}] = M2C_FIELD(&{sym}, {t} *, {off});\n")
            else:
                if cur % 1 == 0:
                    decls.append(f"    {t} sp{cur:X};\n")
                stmts.append(f"    sp{cur:X} = M2C_FIELD(&{sym}, {t} *, {rng.choice([hex(off).upper().replace('0X', '0x'), str(off)])});\n")
            off += w
        slot = start + ((off + 3) // 4 * 4) + rng.choice([0, 0, 4])
        if rng.random() < .15:
            stmts.insert(rng.randint(0, len(stmts)), "    foo();\n")
    use = rng.choice([f"    f(sp{base:X});\n", f"    f(&sp{base:X});\n", f"    f(sp{base:X}[1]);\n", ""])
    if rng.random() < .1:
        decls.append(f"    s32 sp{slot + 8:X};\n")
    body = "".join(decls) + "".join(stmts) + use
    pre = "" if rng.random() < .95 else "#define X 1\n"
    src = f"{pre}void f(void) {{\n{body}}}\n"
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"symbol_stack_block_copy.variants": args}
