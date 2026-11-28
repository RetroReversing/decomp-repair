"""Generators for measured_flag_reload (tests/module_diff.py): m2c's two-bit flag update and the target's assembly rows."""

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n"


def source(rng, p):
    call, value, old, base = p["call"], p["value"], p["old"], p["base"]
    f = lambda: f"M2C_FIELD({base}, s32 *, {p['off']})"
    body = (f"    s32 {old};\n    s32 {value};\n" + rng.choice(["", "", "", "    s32 extra;\n", "    foo();\n"]) +
            f"    if ((u32) ({call}() - {p['start']}) < {p['limit']}) {{\n        {value} = {f()} | {p['mask']};\n    }} else {{\n"
            f"        {value} = {f()} & ~{p['mask']};\n    }}\n    {old} = {f()};\n    {f()} = {value};\n"
            f"    if ({old} & {p['test']}) {{\n        {f()} = (s32) ({old} & ~{p['mask']});\n    }}\n")
    decl = rng.choice([f"s32 {call}();\n"] * 9 + [f"s32 {call}(void);\n", ""])
    define = rng.choice([DEFINE] * 9 + ["#define M2C_FIELD(a, b, c) 0\n", ""])
    return define + decl + f"void update(void *{base}) {{\n{body}}}\n"


def rows(rng, p):
    mask, test, off = p["mask_v"], p["test_v"], p["off_v"]
    reg = rng.choice(["$s0", "$s1", "$s7", "$t0"])
    r = [("|", f"beqz $v0, {rng.choice([48, 12])}", "beql $v0, $zero, 48"),
         ("r", f"addiu $v1, $zero, {-mask - 1 if rng.random() < .93 else -mask}", "addiu $v0, $zero, -33"),
         ("o", "", f"lw $v1, {off}({reg})"),
         (" ", f"sw $v0, {off}({reg})", f"sw $v0, {off}({reg})"),
         ("o", f"lw $v1, {rng.choice([off, off, hex(off)])}({reg if rng.random() < .93 else '$s2'})", ""),
         (" ", f"andi $v0, $v1, {rng.choice([test, hex(test)])}", "andi $v0, $v1, 128")]
    if rng.random() < .1:
        r.pop(rng.randrange(len(r)))
    if rng.random() < .1:
        r.reverse()
    return r


def args(rng):
    mask = rng.choice([0x20, 0x10, 0x4000, 0x8000, 0x1, 0])
    test = rng.choice([0x80, 0x20, 0x100, 0x10000])
    off = rng.choice([20, 4, 0x14])
    names = rng.sample(["a", "b", "c", "d"], 4) if rng.random() < .93 else ["a", "a", "c", "d"]
    names = ["error", "value", "old", "obj"] if rng.random() < .8 else names
    p = {"call": names[0], "value": names[1], "old": names[2], "base": names[3], "off": rng.choice([str(off), hex(off)]), "off_v": off,
         "mask": rng.choice([hex(mask), str(mask)]), "mask_v": mask, "test": rng.choice([hex(test), str(test)]), "test_v": test,
         "start": rng.choice(["0x501", "5"]), "limit": rng.choice(["0x5FFU", "9"])}
    header = rng.choice(["", "", "", "", "typedef volatile s32 vs;", "int __repair_flag_x;"])
    return [source(rng, p), "update", header, rows(rng, p)]


FUNCTIONS = {"measured_flag_reload.variants": args}
