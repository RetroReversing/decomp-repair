"""Generators for carried_store_arms_repairs (tests/module_diff.py): an if/else whose arms each set a variable last, then a run of stores
of it (the module's tests: literals, expressions, types that do or do not hold the literal, extra mentions of the variable)."""

TYPES = ["u8"] * 4 + ["s8", "u16", "s16", "u32", "s32", "int", "unsigned char", "short", "f32", "u8 *"]
VALUES = ["0x96", "5", "0x96", "5", "7", "0x2D - (M2C_FIELD(arg0, u8 *, 0x37) * 2)", "0x196", "-1", "-0x80", "0x7F", "256", "0", "func_1(arg0)", "0xFFFFFFFF", "0x1FFFFFFFFFFFFFFFFF"]
LHS = ["M2C_FIELD(arg0, u8 *, 0x73)", "M2C_FIELD(arg0, u8 *, 0x72)", "M2C_FIELD(arg0, u8 *, 0x71)", "arg0->r", "*p", "arr[1]", "var_v0", "x == y"]


def args(rng):
    ty = rng.choice(TYPES)
    var = rng.choice(["var_v0"] * 5 + ["v", "temp_v0"])
    n = rng.choice([1, 1, 2, 3, 3, 4])
    stores = "".join(f"    {rng.choice(LHS[:7])} = {var};\n" for _ in range(n))
    a1, a2 = rng.choice(VALUES), rng.choice(VALUES)
    extra1 = rng.choice(["", "", "        func_80001000(arg0);\n", "block_6:\n"])
    extra2 = rng.choice(["", "", "block_6:\n", "        g();\n"])
    tail = rng.choice(["", "    func_80002000(arg0);\n"] * 4 + [f"    use({var});\n", f"    {var} = 3;\n"])
    decl = rng.choice([f"    {ty} {var};\n\n"] * 6 + [f"    {ty} *{var};\n", "", f"    s32 other;\n    {ty} {var};\n"])
    mid1 = rng.choice(["", "", f"        {var} = 1;\n"])
    post = rng.choice(["", "", f"    {var};\n"])
    src = (f"void func_80000000(void *arg0) {{\n{decl}    if (M2C_FIELD(arg0, u16 *, 0x6A) == 0xE) {{\n{extra1}{mid1}        {var} = {a1};\n    }} else {{\n{extra2}"
           f"        {var} = {a2};\n    }}\n{stores}{post}{tail}}}\n")
    if rng.random() < .05:
        src = src.replace("} else {", "} else if (x) {", 1)
    if rng.random() < .05:
        src = src.replace("    }\n", "    }\n    if (z) { foo(); }\n", 1)
    return [src, rng.choice(["func_80000000"] * 19 + ["g"])]


FUNCTIONS = {"carried_store_arms_repairs.variants": args}
