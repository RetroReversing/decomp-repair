"""Generators for shared_operand_remainders (tests/module_diff.py): runs of statements reading `(V % K)` / `(V / K)`."""
from .wave3_m_common import func

VARS = ["G", "arg0", "x", "D_80001000", "count"]
KS = ["144", "36", "10", "0x10", "7", "144", "3", "08"]
TYPES = ["s32", "u32", "int", "unsigned int", "unsigned", "s16", "u8", "volatile s32", "f32", "extern s32", "signed char", "const u32"]


def variants(rng):
    var = rng.choice(VARS)
    lines = []
    for _ in range(rng.randint(1, 4)):
        k = rng.choice(KS if rng.random() < .05 else KS[:-1])
        op = rng.choice("%%%/")
        res = rng.choice(["a", "b", "c", var if rng.random() < .1 else "d"])
        expr = rng.choice([f"0xFF - ({var} {op} {k}) * 4", f"({var} {op} {k}) + 1", f"({rng.choice(VARS)} {op} {k})", f"({var} {op} {k}) * ({var} / 2)", "3"])
        lines.append(f"    {res} = {expr};")
        if rng.random() < .15:
            lines.append(rng.choice(["    foo();", "    /* c */", "    if (a) {"]))
    decl = ""
    if rng.random() < .85:
        decl = f"    {rng.choice(TYPES)} {var};\n"
    glob = rng.choice(["", f"{rng.choice(TYPES)} {var};\n", f"u32 other, {var};\n"])
    header = rng.choice(["", f"extern {rng.choice(TYPES)} {var};", ""])
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [glob + func(rng, decl + "\n".join(lines)), name, header]


FUNCTIONS = {"shared_operand_remainders.variants": variants}
