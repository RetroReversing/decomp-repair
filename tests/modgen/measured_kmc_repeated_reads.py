"""Generators for measured_kmc_repeated_reads (tests/module_diff.py): the volatile-global poll (`if (g == 1) { do { } while (g == 1); }`) and the xor read
(`s32 f(s32 arg)` reading `M2C_FIELD(&base, s32 *, off)` twice), each with its 12 target rows; `resolve` is a symbol -> address dict
(WRAPPERS passes its `.get`, or None)."""
from decomprepair.measured_kmc_repeated_reads import variants as _variants

from .wave3_m_common import NAME

DEFINE = "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8*)(expr) + (offset)))\n"


def poll(rng, g, name):
    src = f"extern s32 {g};\n\nvoid {name}(void) {{\n    if ({g} == 1) {{ do {{ }} while ({g} == 1); }}\n}}"
    left = [f"lui $v1, %hi({g})", f"lw $v1, %lo({g})($v1)", "addiu $v0, $zero, 1", "bne $v1, $v0, 40", "nop", "addiu $v1, $zero, 1",
            f"lui $v0, %hi({g})", f"lw $v0, %lo({g})($v0)", "beq $v0, $v1, 24", "nop", "jr $ra", "nop"]
    changes = {6: (f"lui $v0, %hi({g})", "")}
    return src, left, changes


def xor(rng, g, name):
    base, off = rng.choice(["D_80100000", "gBase"]), rng.choice(["4", "0x8", "12"])
    arg = rng.choice(["arg0", "a"])
    expr = f"M2C_FIELD(&{base}, s32 *, {off})"
    src = (DEFINE + f"s32 {name}(s32 {arg}) {{\n    s32 v;\n    if ({arg} != 0) {{ v = {expr} ^ {arg}; }}\n    else {{ v = {expr}; }}\n    return v != 0;\n}}")
    src = src.replace("v", "value") if False else src.replace("s32 v;", "s32 value;").replace("v = ", "value = ").replace("return v ", "return value ")
    left = ["beqz $a0, 28", "nop", f"lui $v0, %hi({g})", f"addiu $v0, $v0, %lo({g})", "lw $v0, ($v0)", f"j {name}+40", "xor $v0, $v0, $a0",
            f"lui $v0, %hi({g})", f"addiu $v0, $v0, %lo({g})", "lw $v0, ($v0)", "jr $ra", "sltu $v0, $zero, $v0"]
    changes = {3: (f"addiu $v0, $v0, %lo({g})", "")}
    return src, left, changes, base, off


def args(rng):
    g = rng.choice(["D_80100020", "gFlag"])
    name = NAME
    resolve = None
    if rng.random() < .5:
        src, left, changes = poll(rng, g, name)
        if rng.random() < .1:
            src = src.replace("== 1) {{", "== 2) {{") if False else src.replace("(g", "(g")
    else:
        src, left, changes, base, off = xor(rng, g, name)
        o = int(off, 0)
        b = rng.choice([0x80100000, 0x80200000])
        resolve = {base: b, g: b + o + (0 if rng.random() < .9 else 4)}
        if rng.random() < .05:
            resolve.pop(g)
    rows = [[" ", l, l] for l in left]
    for i, (a, b) in changes.items():
        rows[i] = [rng.choice(["-", "<", ">"]), a, b]
    if rng.random() < .08:
        rows.pop()
    if rng.random() < .08:
        rows[rng.randrange(len(rows))][1] = "nop"
    if rng.random() < .05:
        src = src.replace("extern s32", "extern u32")
    if rng.random() < .05:
        src += "\n"
    header = rng.choice([""] * 12 + [f"int {g};\n", f"#define {g} 1\n"])
    if rng.random() < .05:
        src = src.replace("{", "{ /* c */", 1) if "M2C" in src else src
    if rng.random() < .1:
        resolve = None
    return [src, name if rng.random() < .97 else "g", header, rows, resolve]


def _run(source, name, header, rows, resolve):
    return _variants(source, name, header, rows, None if resolve is None else resolve.get)


FUNCTIONS = {"measured_kmc_repeated_reads.variants": args}
WRAPPERS = {"measured_kmc_repeated_reads.variants": _run}
