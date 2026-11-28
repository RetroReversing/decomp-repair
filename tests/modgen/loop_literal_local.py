"""Generators for loop_literal_local (tests/module_diff.py): do-loops that store one literal through a pointer, with one to
three plain assignment lines above, with or without an `s32` declaration, calls and extra stores as spoilers."""
from . import common

LITS = ["-1", "0x10", "5", "-0x20", "0", "7", "12", "-3", "0xFF", "007"]


def variants(rng):
    lit = rng.choice(LITS[:9] if rng.random() < .97 else LITS)
    clean = rng.random() < .65  # mostly shapes that qualify, the rest spoilers
    setups = []
    for _ in range(rng.randint(1 if clean else 0, 4)):
        setups.append("    " + rng.choice(["i = 0;", "p = q + 0x3C;", "n = 15;", "s2 = &arr[3];", "x = f(a, (b + 1));", "y = (a) + (b);",
                                           "z = 1 + 2;", "g(1);", "t = a == b;", "w = (a);", "if (a) b = 1;"]))
    decl = rng.choice(["    s32 i;\n", "    int i;\n", "    long k;\n"] if clean else ["    s32 i;\n", "    int i;\n", "    long k;\n", "    u8 i;\n", "    s32 i;\n"])
    body = []
    if clean:
        body.append(f"        {rng.choice(['*(p + 0xF80)', '*(s32 *)(q + 4)', '*(p)', '*p'])} = {lit};")
    for _ in range(rng.randint(0, 2) if clean else rng.randint(1, 3)):
        if clean:
            body.append("        " + rng.choice(["i++;", "x = 1;", "*p = 0;", "*(q + 8) = 0;"]))
            continue
        body.append("        " + rng.choice([f"*(p + 0xF80) = {lit};", f"*(s32 *)(q + 4) = {lit};", "*p = 0;", f"*(p) = {lit};",
                                               "f(1);", "i++;", "x = 1;", "*(q + 8) = 3;", f"*p == {lit};", f"* p ={lit};"]))
    kind = "do" if clean else rng.choice(["do", "do", "do", "for", "while"])
    loop = {"do": "    do {\n" + "\n".join(body) + "\n    } while (i < n);\n",
            "for": "    for (i = 0; i < n; i++) {\n" + "\n".join(body) + "\n    }\n",
            "while": "    while (i < n) {\n" + "\n".join(body) + "\n    }\n"}[kind]
    if not clean and rng.random() < .1:
        loop = "    " + rng.choice(["x = 1; ", "/* c */ "]) + loop.lstrip()
    pre = "\n".join(setups) + ("\n" if setups else "")
    src = "void func_80001000(int *p, int *q) {\n" + decl + pre + loop + "}\n"
    if rng.random() < .1:
        src = src.replace(f"lit_{abs(int(lit, 0)):X}" if False else "i = 0;", "lit_10 = 0;")
    if rng.random() < .05:
        src += common.c_text(rng, 4)
    return [src, rng.choice(["func_80001000"] * 12 + ["missing"])]


FUNCTIONS = {"loop_literal_local.variants": variants}
