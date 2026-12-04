"""Generators for constant_minuend_split (tests/module_diff.py): `return C - (CALL(...) + K);` after an early-return `if`,
with a listing that builds the constant after a `jal` and subtracts."""


def args(rng):
    c = rng.choice(["0x2A", "0x2A", "42", "0x10", "-5"])
    k = rng.choice(["3", "3", "0x4", "1"])
    sign = rng.choice(["+", "+", "-"])
    call = rng.choice(["func_X", "func_X", "other", "func_V"])
    proto = rng.choice(["s32", "s32", "int", "u32", "unsigned int", "void", "u8", "M2C_UNK"])
    first = rng.choice(["    s32 t;", "    s32 i;", "    h = 1;"])
    early = rng.choice(["    if (arg1 != 0) {\n        return 0;\n    }", "    if (arg1) {\n        g();\n    }", "    if (arg1 != 0) { return 0; }"])
    last = rng.choice([f"    return {c} - ({call}(arg0) + {k});".replace("+", sign, 1) if False else f"    return {c} - ({call}(arg0) {sign} {k});",
                       f"    arg2 = {c} - ({call}(arg0) {sign} {k});", f"    return {c} - ({call}(arg0) {sign} {k})", f"    return {c} - ({call}(arg0));"])
    mid = rng.choice(["", "    t = 3;\n"])
    src = f"{proto} func_X(void *);\ns32 other(void *);\n\ns32 func_80030000(void *arg0, s32 arg1, s32 arg2) {{\n{first}\n{mid}{early}\n{last}\n}}\n"
    cv = int(c, 0) if c != "-5" else -5
    kk = int(k, 0)
    step = kk if sign == "+" else -kk
    if rng.random() < .15:
        step += rng.choice([1, -1])
    if rng.random() < .1:
        cv += 1
    asm = ["jal func_X", "nop", f"addiu $v1, $zero, {cv}", f"addiu $v0, $v0, {step}", "subu $v0, $v1, $v0"]
    if rng.random() < .2:
        asm = [asm[0], asm[1], asm[3], asm[2], asm[4]]
    if rng.random() < .1:
        asm[2] = f"ori $v1, $zero, 0x{cv & 0xffff:x}"
    if rng.random() < .1:
        asm.insert(2, "addiu $a0, $v0, %lo(sym)")
    listing = "glabel func_80030000\n" + "\n".join("    /* 0 */  " + a for a in asm) + "\nendlabel func_80030000\n"
    if rng.random() < .05:
        listing = ""
    header = rng.choice(["", "", "s32 other2(void);\n"])
    return [src, rng.choice(["func_80030000"] * 19 + ["nope"]), header, rng.choice(["mips"] * 19 + ["arm"]), listing]


FUNCTIONS = {"constant_minuend_split.variants": args}
