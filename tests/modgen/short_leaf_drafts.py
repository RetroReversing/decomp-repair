"""Generators for short_leaf_drafts (tests/module_diff.py): each of the six short KMC leaf shapes with its m2c draft, plus perturbations."""
from .common import mutate


def _asm(lines, rng):
    text = "\n".join(lines)
    if rng.random() < .3:
        text = "glabel f\n" + "\n".join(f"/* {i:X} 0 00000000 */ {l}" if rng.random() < .3 else l for i, l in enumerate(lines)) + "\nendlabel f\n"
    return text


def case(rng):
    kind = rng.choice(["sqrt", "half", "half", "bit", "bit", "frame", "frame", "varargs", "varargs", "indexed", "indexed"])
    sym = rng.choice(["sState", "D_800A1000", "gFlags"])
    off = rng.choice([0, 12, 0xC, 4])
    rel = f"{sym} + {off}" if off else sym
    header = rng.choice(["", "", "", "extern s32 q;\n", f"extern volatile s32 {sym};", "#define __builtin_sqrtf x", "int __repair_frame;"])
    name = "f"
    if kind == "sqrt":
        a = rng.choice([["jr $ra", "sqrt.s $fv0, $fa0"], ["jr $ra", "sqrt.s $f0, $f12"], ["jr $ra", "sqrt.s $f0, $fa1"]])
        callee = rng.choice(["f", "f", "sqrtf", "g"])
        arg = rng.choice(["x", "x", "y"])
        src = f"f32 f(f32 x) {{ return {callee}({arg}); }}\n"
        if rng.random() < .1:
            src = src.replace("f32 f", "float f").replace("f32 x", "float x")
        return src, name, _asm(a, rng), header
    if kind == "half":
        val = rng.choice([0xABCD, 0x8000, 0xFFFF, 0x7FFF, 100])
        a = [f"ori $v0, $zero, {hex(val)}", f"lui $at, %hi({rel})", "jr $ra", f"sh $v0, %lo({rel})($at)"]
        if rng.random() < .1:
            a[3] = f"sh $v0, %lo({sym} + 8)($at)"
        sval = val if rng.random() < .93 else val + 1
        soff = off if rng.random() < .93 else 2
        src = f"void f(void) {{ M2C_FIELD(&{sym}, s16 *, {hex(soff)}) = {hex(sval)}; }}\n"
        return src, name, _asm(a, rng), header
    if kind == "bit":
        mask = rng.choice([0x4000, 0x40, 0x1])
        a = [f"lui $v0, %hi({rel})", f"lw $v0, %lo({rel})($v0)", f"andi $v0, $v0, {hex(mask)}", "jr $ra", "sltu $v0, $zero, $v0"]
        if rng.random() < .08:
            a[4] = "slt $v0, $zero, $v0"
        smask = mask if rng.random() < .93 else 0x80
        soff = off if rng.random() < .93 else 8
        t = rng.choice(["s32", "u32"])
        body = rng.choice([f"    return (M2C_FIELD(&{sym}, {t} *, {soff}) & {hex(smask)}) != 0;", f"    return (M2C_FIELD(&{sym}, {t} *, {soff}) & {hex(smask)}) != 0;\n", "    return 0;"])
        src = f"s32 f(void) {{\n{body}\n}}\n"
        return src, name, _asm(a, rng), header
    if kind == "frame":
        size = rng.choice([24, 8, 16, 0x7ff8, 0x8000, 12])
        val = rng.choice([1, 1, -1, 5, 0x10])
        a = [f"addiu $sp, $sp, -{size}", f"addiu $v0, $zero, {val}", "jr $ra", f"addiu $sp, $sp, {size if rng.random() < .93 else size - 8}"]
        sv = val if rng.random() < .93 else val + 1
        src = f"s32 f(void) {{ return {sv}; }}\n"
        return src, name, _asm(a, rng), header
    if kind == "varargs":
        a = ["sw $a0, ($sp)", "sw $a1, 4($sp)", "sw $a2, 8($sp)"] + rng.choice([["jr $ra", "sw $a3, 12($sp)"], ["sw $a3, 12($sp)", "jr $ra", "nop"], ["sw $a3, 16($sp)", "jr $ra", "nop"]])
        ty = rng.choice(["s32", "u32", "M2C_UNK"])
        src = f"void f(s32 first, {ty} a, M2C_UNK b, {ty} c) {{ }}\n" if rng.random() < .9 else "void f(s32 first, M2C_UNK a, M2C_UNK b, M2C_UNK c) { use(a); }\n"
        return src, name, _asm(a, rng), header
    shift = rng.choice([2, 2, 3, 9])
    base = rng.choice([8, 0x10])
    a = [f"lw $v0, {base}($a0)", "andi $a1, $a1, 0xFFFF" if rng.random() < .9 else "andi $a1, $a1, 255", f"sll $a1, $a1, {shift}", "addu $v0, $a1, $v0", "sh $a2, ($v0)",
         f"lw $v0, {base}($a0)", "addu $v0, $a1, $v0", "sh $a3, 2($v0)", f"lw $v0, {base}($a0)", "lhu $v1, 0x12($sp)", "addu $a1, $a1, $v0", "jr $ra", "sh $v1, 4($a1)"]
    sh = shift if rng.random() < .95 else 1
    stride = 1 << sh
    sb = base if rng.random() < .95 else 4
    cast = "(s16 *)" if rng.random() < .6 else ""
    src = (f"void f(void *obj, s32 idx, s16 a, s16 b, u16 c) {{\n    s32 tmp;\n    tmp = (idx & 0xFFFF) * {stride};\n"
           f"    *{cast}(tmp + M2C_FIELD(obj, s32 *, {sb})) = a;\n    M2C_FIELD((tmp + M2C_FIELD(obj, s32 *, {sb})), s16 *, 2) = b;\n"
           f"    M2C_FIELD((tmp + M2C_FIELD(obj, s32 *, {sb})), u16 *, 4) = c;\n}}\n")
    if rng.random() < .93:
        src = src.replace("void f(void *obj, s32 idx", "void f(void *obj, s32 idx", 1)
    else:
        src = src.replace("s32 idx", "u16 idx")
    return src, name, _asm(a, rng), header


def variants_args(rng):
    s, n, asm, h = case(rng)
    return [s, rng.choice([n] * 20 + ["g"]), asm, h]


def applies_args(rng):
    return [case(rng)[2]]


FUNCTIONS = {"short_leaf_drafts.variants": variants_args, "short_leaf_drafts.applies": applies_args}
