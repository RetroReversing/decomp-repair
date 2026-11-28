"""Generators for entry_base_init_repairs (tests/module_diff.py): m2c drafts where a local is read before `base = &D_xxxx;` assigns it."""
NAME = "func_80001234"


def variants(rng):
    var = rng.choice(["base", "p"])
    value = rng.choice(["&D_80001234", "& D_80001234", "0x10", "5u", "arg0", "other", "&D_1"])
    decls = rng.choice(["    s32 *base;\n    s32 i;\n", "    s32 *base;\n", "    s32 *base;\n    s32 i = 0;\n", "", "\n    s32 *base;\n", "    s32 *base[4];\n    volatile s32 j;\n"])
    decls = decls.replace("base", var)
    pre = rng.choice(["", "    i = 0;\n", "    foo();\n"])
    read = rng.choice([f"    t = {var} - 1;\n", f"    t = {var};\n", f"    bar({var});\n", f"    {var}[0] = 1;\n"])
    between = rng.choice(["", "    x = 2;\n", f"    {var} = &D_5;\n", f"    q = &{var};\n"])
    assign = rng.choice([f"    {var} = {value};\n", f"\t{var} = {value};\n", f"    {var} = {value}; \n"])
    after = rng.choice(["", f"    use({var});\n", f"    {var} = 3;\n"])
    if rng.random() < .1:
        pre, read = read, pre
    ps = rng.choice(["s32 arg0", "s32 arg0, s32 arg1", "void", "s32 *arg0"])
    src = f"void {NAME}({ps}) {{\n{decls}{pre}{read}{between}{assign}{after}}}\n"
    return [src, NAME, ""]


FUNCTIONS = {"entry_base_init_repairs.variants": variants}
