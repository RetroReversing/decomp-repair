"""Generators for global_read_store_copy (tests/module_diff.py): `V = G; G = (V + 1) & mask;` counters."""
from . import common


def variants(rng):
    ind = rng.choice(["    ", "  ", "\t"])
    v = rng.choice(["id", "var_a0", "temp"])
    g = rng.choice(["gNext", "D_80001000", "id" if rng.random() < .1 else "gCount"])
    ty = rng.choice(["s32", "u32", "int", "unsigned int", "short", "s8"] * 2 + ["float"])
    decl = f"{ind}{ty} {v};\n" if rng.random() < .9 else ""
    expr = rng.choice([f"({v} + 1) & 0x7FFFFFFF"] * 12 + [f"{v} + 1", f"{v}*2 + {v}", "5", f"x + {v}x"])
    pair = f"{ind}{v} = {g};\n{ind}{g} = {expr};\n"
    other = f"{ind}{v} = 0;\n" if rng.random() < .9 else ""
    extra = rng.choice([""] * 6 + [f"{ind}p = &{v};\n", f"{ind}{v}_read = 1;\n", f"{ind}int {g};\n", f"{ind}asm(\"\");\n", f"{ind}if (x) {{\n{ind}{ind}{v} = {g};\n{ind}{ind}{g} = {v} + 2;\n{ind}}}\n"])
    if rng.random() < .15:
        pair = pair.replace(f"{ind}{g} =", f"{ind}  {g} =", 1)
    body = decl + other + pair + extra + (common.c_text(rng, 3) + "\n" if rng.random() < .2 else "")
    return ["void f(void) {\n" + body + "}\n" + rng.choice(["", "int h(void) { return 1; }\n"]), rng.choice(["f"] * 9 + ["zz"])]


FUNCTIONS = {"global_read_store_copy.variants": variants}
