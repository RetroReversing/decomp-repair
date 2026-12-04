"""Generators for measured_kmc_scalar_shapes (tests/module_diff.py): diff rows for each shape the module recognises, with matching
and mismatching C. `resolve` (Python: a callable) is a symbol -> address map; WRAPPERS turns it into `dict.get`."""
from decomprepair import measured_kmc_scalar_shapes as mod

SYMS = {"D_80000F00": 0x80000F00, "D_80001000": 0x80001000, "D_80002000": 0x80002000}


def rows_of(lines, changed):
    rows = []
    for i, line in enumerate(lines):
        if i in changed:
            rows.append((rng_mark(), line, changed[i]))
        else:
            rows.append((" ", line, line))
    return rows


MARKS = ["s", "i", "r", "d", "s"]
_rng = None


def rng_mark():
    return _rng.choice(MARKS)


def hexa(rng, n):
    return rng.choice([str(n), hex(n), hex(n).upper().replace("0X", "0x")]) if n >= 0 else str(n)


def mask_case(rng):
    base, first, second = rng.choice([4, 8, 0x10, 12]), rng.choice([0, 2, 4]), rng.choice([2, 6, 8])
    s, left, right = rng.randint(1, 4), rng.randint(1, 15), rng.randint(1, 15)
    asm = [f"lw $v0, {base}($a0)", "andi $a1, $a1, 65535", f"sll $a1, $a1, {s}", "andi $a2, $a2, 65535", f"sll $a2, $a2, {left}", "addu $v0, $a1, $v0",
           f"sh $a2, {first}($v0)", f"lw $v0, {base}($a0)", "andi $a3, $a3, 65535", f"sll $a3, $a3, {right}", "addu $a1, $a1, $v0", "jr $ra", f"sh $a3, {second}($a1)"]
    changed = {3: "", 8: ""} if rng.random() < .9 else {3: "", 8: "nop"}
    rows = rows_of(asm, changed)
    scale = 1 << (s if rng.random() < .93 else s + 1)
    n = "f"
    names = rng.choice([("obj", "i", "x", "y"), ("o", "k", "a", "b")])
    sig = "void %s(void *%s, s32 %s, s32 %s, s32 %s)" % ((n,) + names)
    o, i, x, y = names
    src = (f"{sig}\n{{\n    s32 off;\n    off = ({i} & 0xFFFF) * {hexa(rng, scale)};\n    M2C_FIELD((off + M2C_FIELD({o}, s32 *, {hexa(rng, base)})), s16 *, {hexa(rng, first)}) = (s16) (({x} & 0xFFFF) << {hexa(rng, left)});\n"
           f"    M2C_FIELD((off + M2C_FIELD({o}, s32 *, {hexa(rng, base)})), s16 *, {hexa(rng, second if rng.random() < .93 else second + 2)}) = (s16) (({y} & 0xFFFF) << {hexa(rng, right)});\n}}\n")
    return src, "f", "", rows, None, []


def sqrt_case(rng):
    asm = ["bltz $a0, 32", "move $v0, $zero", "mtc1 $a0, $f0", "nop", "cvt.s.w $f0, $f0", "sqrt.s $f0, $f0", "trunc.w.s $f2, $f0", "mfc1 $v0, $f2", "jr $ra", "nop"]
    rows = rows_of(asm, {rng.randint(0, 9): "x"})
    src = "s32 f(s32 x)\n{\n    s32 r;\n    r = 0;\n    if (x >= 0) {\n        r = (s32) sqrtf((f32) x);\n    }\n    return r;\n}\n"
    flags = rng.choice([["-O2", "-ffast-math"], ["-ffast-math", "-fno-fast-math"], ["-O2"], []])
    hdr = rng.choice(["", "", "/* __builtin_sqrtf */\n", "float __builtin_sqrtf(float);\n"])
    return src, "f", hdr, rows, None, flags


def store_case(rng):
    base, field = rng.choice(["D_80001000", "tbl"]), rng.choice([0, 2, 4, 0x10])
    asm = [f"lui $v0, %hi({base})", f"lw $v0, %lo({base})($v0)", "andi $a0, $a0, 255", "sll $a0, $a0, 1", "addu $a0, $a0, $v0", rng.choice(["ori $v0, $zero, 65535", "ori $v0, $zero, 0xffff", "ori $v0, $zero, 0xFFFF"]),
           "jr $ra", f"sh $v0, {field}($a0)"]
    rows = rows_of(asm, {5: rng.choice(["addiu $v0, $zero, -1", "addiu $v0, $zero, -0x1", "addiu $v0, $zero, 1"])})
    src = f"void f(s32 idx)\n{{\n    M2C_FIELD((((idx & 0xFF) * 2) + {base}), {rng.choice(['s16', 's16', 'u16'])} *, {hexa(rng, field if rng.random() < .93 else field + 2)}) = {rng.choice(['65535', '0xFFFF', '0xffffU', '65534'])};\n}}\n"
    return src, "f", "", rows, None, []


def clear_case(rng):
    base = rng.choice(["D_80001000", "D_80002000"])
    count = rng.choice([4, 16, 256, 0x100])
    asm = ["move $v1, $zero", f"lui $a0, %hi({base})", f"addiu $a0, $a0, %lo({base})", "andi $v0, $v1, 65535", "sll $v0, $v0, 2", "addu $v0, $v0, $a0", "sw $zero, ($v0)", "addiu $v1, $v1, 1",
           "andi $v0, $v1, 65535", f"sltiu $v0, $v0, {count}", "bnel $v0, $zero, 16", "andi $v0, $v1, 65535", "jr $ra", "nop"]
    rows = rows_of(asm, {6: "sb $zero, ($v0)"} if rng.random() < .95 else {6: "sh $zero, ($v0)"})
    sb = rng.choice(["D_80000F00", "D_80001000", "D_80002000"])
    off = SYMS[base] - SYMS[sb]
    src = (f"void f(void)\n{{\n    s32 i;\n    i = 0;\n    do {{\n        *(((i & 0xFFFF) * 4) + ((char *)&{sb} + {hexa(rng, off if rng.random() < .93 else off + 4) if off >= 0 else '0x1'})) = 0;\n"
           f"        i += 1;\n    }} while ((u32) (i & 0xFFFF) < {hexa(rng, count if rng.random() < .95 else 3)});\n}}\n")
    res = rng.choice([None, dict(SYMS), dict(SYMS), {}, {"D_80001000": 0x80001000}])
    return src, "f", "", rows, res, []


def table_case(rng):
    base = rng.choice(["table", "D_80001000"])
    asm = ["beqz $a0, 32", "addiu $v0, $zero, 1", "sll $v0, $a0, 2", f"lui $at, %hi({base})", "addu $at, $at, $v0", f"lw $v0, %lo({base})($at)", "addu $v0, $v0, $a1", "lbu $v0, ($v0)", "jr $ra", "andi $v0, $v0, 255"]
    rows = rows_of(asm, {5: f"lb $v0, %lo({base})($at)" if rng.random() < .95 else "lh $v0, 4($at)"})
    b = base if rng.random() < .95 else "other"
    src = f"extern char {b}[];\ns32 f(s32 a, s32 b)\n{{\n    u8 value;\n    value = 1;\n    if (a != 0) {{ value = *(u8 *)(*({b} + (a * 4)) + b); }}\n    return value & 0xFF;\n}}\n"
    return src, "f", rng.choice(["", "", f"extern int {base};\n"]), rows, None, []


def case_case(rng):
    start, count, adjust = rng.choice([(0x30, 10, 0x20), (1, 5, 7), (65, 26, 32)])
    name = "f" if rng.random() < .93 else "g"
    asm = [f"addiu $v0, $a0, -{start}", "andi $v0, $v0, 255", f"sltiu $v0, $v0, {count}", "bnez $v0, 28", "move $v1, $a0", f"j {name}+36", "andi $v0, $v1, 255", f"addiu $v0, $a0, {adjust}", "andi $v0, $v0, 255", "jr $ra", "nop"]
    rows = rows_of(asm, {i: asm[i] + "x" for i in rng.sample(range(11), rng.choice([4, 4, 4, 3]))})
    src = (f"s32 f(s32 arg)\n{{\n    if ((u32) ((arg - {hexa(rng, start)}) & 0xFF) >= {hexa(rng, count)}) {{\n        goto lbl;\n    }}\n    return (arg + {hexa(rng, adjust if rng.random() < .95 else 1)}) & 0xFF;\n"
           f"    lbl: {{\n        return arg & 0xFF;\n    }}\n}}\n")
    return src, "f", "", rows, None, []


def loop_case(rng):
    table = "D_80001000"
    tail = rng.choice([1, -1])
    ev = [f"lui $t1, %hi({table})", f"addiu $t1, $t1, %lo({table})", "andi $v0, $a2, 65535", "sll $v0, $v0, 2", "addu $v0, $v0, $t1", "lw $a1, ($v0)", "beql $a1, $zero, 12", "addiu $a2, $a2, 1",
          "lw $v0, 4($a1)", "beql $v0, $a0, 20", "addiu $t0, $zero, 1"]
    fill = ["nop"] * 15 + ["sltiu $v0, $v0, 2048", f"addiu $v0, $v0, {tail}", "jr $ra"]
    asm = ev + fill
    if rng.random() < .1:
        asm[-2] = "addiu $v0, $v0, 5"
    changed = {5: "lb $a1, ($v0)", 12: "x", 20: "y"}
    rows = rows_of(asm, changed)
    sb = rng.choice(["D_80000F00", "D_80001000"])
    off = SYMS[table] - SYMS[sb]
    op = "+" if rng.random() < .5 else "-"
    names = rng.choice([("test", "index", "found", "entry", "arg"), ("t", "i", "f", "e", "a"), ("t", "i", "t", "e", "a")])
    t, i, f, e, a = names
    src = (f"u8 f(s32 {a})\n{{\n    s32 {t};\n    s32 {i};\n    s32 {f};\n    void *{e};\n    {i} = 0;\n    {f} = 0;\n    do {{\n"
           f"        {e} = *((({i} & 0xFFFF) * 4) + ((char *)&{sb} + {hexa(rng, off if off >= 0 else 1)}));\n        if (({e} != NULL) && (M2C_FIELD({e}, s32 *, 4) == {a})) {{\n            {f} = 1;\n        }}\n"
           f"        {i} += 1;\n        {t} = {f} & 0xFF;\n    }} while (({t} == 0) & ((u32) ({i} & 0xFFFF) < 0x800U));\n    if ({t} != 0) {{\n        M2C_FIELD({e}, u8 *, 2) = (u8) (M2C_FIELD({e}, u8 *, 2) {op} 1);\n    }}\n"
           f"    return M2C_FIELD({e}, u8 *, 2);\n}}\n")
    if rng.random() < .1:
        src = src.replace("    do {", "    /* c */ do {")
    hdr = rng.choice(["", "", "#define test 1\n"])
    res = rng.choice([dict(SYMS), dict(SYMS), dict(SYMS), None])
    return src, "f", hdr, rows, res, []


def args(rng):
    global _rng
    _rng = rng
    case = rng.choice([mask_case, sqrt_case, store_case, clear_case, table_case, case_case, loop_case, loop_case])(rng)
    src, name, hdr, rows, res, flags = case
    if rng.random() < .05:
        rows = rows[:-1]
    if rng.random() < .03:
        rows = [(" ", l, r) for _, l, r in rows]
    if rng.random() < .05:
        name = "nope"
    return [src, name, hdr, rows, res, flags]


def run(source, name, header, rows, res, flags):
    return mod.variants(source, name, header, rows, resolve=None if res is None else res.get, flags=flags)


FUNCTIONS = {"measured_kmc_scalar_shapes.variants": args}
WRAPPERS = {"measured_kmc_scalar_shapes.variants": run}
