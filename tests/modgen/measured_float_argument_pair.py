"""Generators for measured_float_argument_pair (tests/module_diff.py): a call with two float-bit literals, and the measured target/candidate rows."""
HI = [0x437F, 0x4000, 0x3F80, 0x40A0, 0x4120, 0x3F00, 0x42C8, 0x7F80, 0x0001, 0x4040]


def args(rng):
    callee = rng.choice(["compute", "func_80001000", "setspeed"])
    h1, h2 = rng.choice(HI[:6]), rng.choice(HI[:6])
    third = rng.choice(["u8", "u8 c", "s32", "s32 d"])
    p1, p2 = rng.choice(["M2C_UNK", "s32", "s32 a", "u32 b", "int", "unsigned", "const s32 x", "f32", "float q"]), rng.choice(["s32", "M2C_UNK", "int y"])
    proto = rng.choice(["", "", "", "extern "]) + f"s8 {callee}({p1}, {p2}, {third});"
    lit = lambda h: rng.choice([hex(h << 16), str(h << 16), f"{hex(h << 16)}U", f"(s32){hex(h << 16)}", "0x10"] if rng.random() < .2 else [hex(h << 16)])
    sp = rng.choice(["", " "])
    call = f"    r = {callee}({lit(h1)},{sp}{lit(h2)}, value);"
    ncalls = rng.choice([1, 1, 1, 1, 2])
    body = "\n".join([call] * ncalls)
    if rng.random() < .05:
        body = "    volatile int z;\n" + body
    name = rng.choice(["work"] * 12 + [callee])
    src = f"{proto}\nvoid {name}(void) {{\n{body}\n}}\n"
    if rng.random() < .05:
        src += proto.replace("s8", "int") + "\n"
    ha, hb = (h1, h2) if rng.random() < .9 else (h1 + 1, h2)
    hx = lambda h: rng.choice([hex(h), hex(h), str(h)])
    target = [f"lui $at, {hx(ha)}", f"mtc1 $at, $f12", f"lui $at, {hx(hb)}", f"mtc1 $at, $f14", "lui $a2, %hi(value)", f"jal {callee}", "lbu $a2, %lo(value)($a2)"]
    if rng.random() < .05:
        target[1] = "mtc1 $at, $f13"
    cand = [f"lui $a0, {hx(h1)}", "lui $a2, %hi(value)", "lbu $a2, %lo(value)($a2)", f"jal {callee}", f"lui $a1, {hx(h2)}"]
    if rng.random() < .1:
        cand[0] = cand[0].replace("a0", "a3")
    n = rng.choice([20] * 12 + [10, 14, 15, 80, 81])
    rows = [["r", target[i] if i < len(target) else "nop", cand[i] if i < len(cand) else "nop"] for i in range(n)]
    if rng.random() < .05:
        rows = [["r", "", c] for _, _, c in rows]
    header = rng.choice([""] * 8 + [f"s8 {callee}(f32, f32, u8);", "int other(int);"])
    return [src, "work" if rng.random() < .95 else "nope", header, rows]


FUNCTIONS = {"measured_float_argument_pair.variants": args}
