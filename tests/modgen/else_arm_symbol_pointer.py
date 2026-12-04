"""Generators for else_arm_symbol_pointer (tests/module_diff.py): a dispatch `if (..T[0].. T[1]..) {..} else if (..) ..` over a
global array, with `if (A || B) f = 1;` arms."""
from .wave3_m_common import func


def cond(rng, sym):
    return rng.choice([f"{sym}[0] == n + 1 && {sym}[1] == m", f"{sym}[0] != n - 1 || {sym}[1] != m", f"{sym}[0] == 3", f"{sym}[1] != m",
                       f"({sym}[0] == 1 || {sym}[1] == 2)", f"{sym}[ 0 ] > 1", f"{sym}[1] == 2"])


def arm(rng, sym):
    r = rng.random()
    if r < .4:
        return rng.choice([f"if ({sym}[0] != n || {sym}[1] != m) f = 1;", f"if ({sym}[0] != n || {sym}[1] != m || q) f = 1;", f"if (a || b) f = 1;",
                           f"if ({sym}[0] != n  ||  {sym}[1] != m) f = 1; else g = 2;", f"if (a ||) f = 1;", f"if ({sym}[0] != n ||{sym}[1]) f = 1;"])
    if r < .7:
        return f"if ({cond(rng, sym)}) {{ f = {sym}[0]; }}"
    return rng.choice([f"f = {sym}[1];", f"if ({cond(rng, sym)}) f = 2;"])


def body(rng, sym):
    parts = [f"if ({cond(rng, sym)}) {{ f = 0; x = {sym}[1]; }}"]
    for _ in range(rng.randint(1, 3)):
        parts.append("else " + (arm(rng, sym) if rng.random() < .85 else f"{{ if ({cond(rng, sym)}) f = 3; }}"))
    if rng.random() < .1:
        parts.insert(rng.randint(1, len(parts)), rng.choice(["break;", "volatile int z;", "lab: f = 1;"]))
    sep = rng.choice(["\n    ", " ", "\n"])
    text = sep.join(parts)
    if rng.random() < .15:
        text = "if (mode == 0) {\n" + text + "\n} else if (mode == 1) { f = 5; }"
    return "    " + text


def variants(rng):
    sym = rng.choice(["T", "tbl", "D_80001000"])
    ty = rng.choice(["u8", "s32", "unsigned char", "const u16", "signed int", "char"])
    pre = rng.choice([f"extern {ty} {sym}[4];\n", f"extern {ty} {sym}[];\n", f"extern {ty}  {sym} [2];\n", "", f"extern {ty} {sym};\n"])
    if rng.random() < .05:
        pre += f"s32 p_{sym};\n"
    src = func(rng, body(rng, sym), pre=pre)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [src, name]


FUNCTIONS = {"else_arm_symbol_pointer.variants": variants}
