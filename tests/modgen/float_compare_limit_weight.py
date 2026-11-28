"""Generators for float_compare_limit_weight (tests/module_diff.py)."""
from . import common

NAMES = ["tick", "func_80005000", "scroll"]


def source(rng, name):
    if rng.random() < 0.06:
        return common.c_text(rng, 20)
    pre_limit = rng.choice(["", "/* limit */\n", "extern f32 limit;\n", "extern f32 limit, limit2;\n"])
    indent = rng.choice(["    ", "\t", "  \t"])
    n_ifs = rng.choice([1, 2, 4])
    ifs = []
    for k in range(n_ifs):
        lit = rng.choice(["0.0f", "0.5F", ".5f", "1.f", "1e-2f", "1E+2F", "0.0", "1f"])
        op = rng.choice(["<", "<=", ">", ">=", "==", "!=", "<<"])
        if rng.random() < 0.65:
            tail = rng.choice([")", " && flag)", " || flag)"])
            cond = f"(f32) y {op} {lit}{tail}"
            if rng.random() < 0.25:
                cond = f"a < 0.0f && {cond}"
        else:
            head = rng.choice(["(", "(flag && ", "(flag || "])
            cond = f"{head}{lit} {op} (f32) y)"
        if k > 0 and rng.random() < 0.3:
            ifs.append(f" else if ({cond}) {{\n{indent}    reset({k});\n{indent}}}")
        elif rng.random() < 0.05:
            ifs.append(f"\n{indent}if ({cond} {{\n{indent}    reset({k});\n{indent}}}")
        else:
            ifs.append(f"\n{indent}if ({cond}) {{\n{indent}    reset({k});\n{indent}}}")
    return (f"{pre_limit}void {name}(s32 y, s32 flag) {{\n"
            f"{indent}/* é */\n"
            f"{indent}D_SCROLL -= 0.5;" + "".join(ifs) + ("" if rng.random() < 0.06 else "\n}\n"))


def asm_text(rng):
    c = rng.random()
    if c < 0.08:
        return None
    if c < 0.15:
        return ""
    if c < 0.25:
        return "slt $v0, $s1, $zero\nc.lt.d $f2, $f0\n"
    op = rng.choice(["c.lt.s", "c.le.s", "c.eq.s", "c.olt.s", "c.ole.s", "c.ult.s", "c.ule.s", "c.ueq.s"])
    return f"mtc1 $zero, $f0\n{op} $f2, $f0\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.92 else "other"
    return [source(rng, fn), name, asm_text(rng)]


FUNCTIONS = {"float_compare_limit_weight.variants": args}
