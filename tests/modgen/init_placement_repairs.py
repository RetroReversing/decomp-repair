"""Generators for init_placement_repairs (tests/module_diff.py): leading `T name = value;` declarations followed by plain
calls, control statements, reads of the variable and braces."""
from . import common

TYPES = ["s32", "u32", "u8", "s16", "int", "unsigned int", "unsigned short", "char", "f32", "short", "u16", "unsigned char"]
VARS = ["var_s0", "i", "temp_v0", "sp10", "count"]


def variants(rng):
    names = rng.sample(VARS, rng.randint(1, 3))
    decls = []
    for n in names:
        value = rng.choice(["0", "1", "-1", "0x10", "arg0", "other", n, "5"])
        decls.append(f"    {rng.choice(TYPES)} {n} = {value};")
    if rng.random() < .3:
        decls.append("    s32 plain;")
    stmts = []
    for _ in range(rng.randint(1, 10)):
        n = rng.choice(names)
        stmts.append("    " + rng.choice([
            "func_80001000(1, 2);", "g(a, (b + 1));", f"x = {rng.choice(names)} + 1;", f"{n} = 4;", "h();", "y = z;", "if (a) {", "}",
            "do {", "return;", "lab:", "switch (a) {", f"foo({n});", "{", "k = f(a[1], b);", "while (x) y--;", "for (;;) ;"]))
    src = "void func_80001000(int a) {\n" + "\n".join(decls) + "\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("\n", "\n    ", 1) if rng.random() < .3 else src
    if rng.random() < .05:
        src += common.c_text(rng, 5)
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"]), rng.choice([6, 6, 6, 1, 2, 12])]


FUNCTIONS = {"init_placement_repairs.variants": variants}
