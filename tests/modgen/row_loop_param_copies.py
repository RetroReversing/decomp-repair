"""Generators for row_loop_param_copies: an m2c compare-and-swap row sort (goto loop) and parameters used in a loop."""
from . import common


def generate(rng):
    v, j = rng.choice([("var_s3", "var_s0"), ("i", "j")])
    n, base, stride = rng.choice([("arg1", "arg0", "arg2"), ("count", "base", "size")])
    cmp = rng.choice(["arg3", "cmp"])
    params = rng.choice([f"s32 {base}, s32 {n}, u32 {stride}, s32 (*{cmp})(s32, s32)", f"s32 {base}, s32 {n}", f"void", f"s32 {base}, s32 {n}, u32 {stride}, s32 (*{cmp}", f"s32 {base}, s32 {n}, u32 {stride}, s32 (*{cmp})(s32, s32)"])
    pad = rng.choice(["    s32 pad[4];\n", "    s32 pad[3];\n", "    s32 pad[1];\n", "", "    s32 pad[0];\n"])
    pre = rng.choice([f"{j} = {n} - 1;", f"{j} = {n} - 1; ", f"{j} = {n};"])
    end_pre = pre if rng.random() < .9 else f"{j} = 0;"
    cond = rng.choice([f"{v} < {n}", f"{v} < {n}", f"{j} < {n}"])
    lab = rng.choice(["__repair_rows", "L"])
    tailn = rng.choice([n, n, "other"])
    inner = rng.choice([f"if ({cmp}({base} + temp, {base}) > 0) {{ x = 0; }}", f"{base} = 3;", f"{j} -= 1;", f"y = &{base};", f"{n}++;", "go();"])
    loop = rng.choice(["do {", "while (1) {", "for (;;) {", "{"])
    src = (f"void f({params}) {{\n    s32 temp;\n    s32 {v};\n    s32 {j};\n{pad}\n    {v} = 0;\n    if ({n} > 0) {{\n        {pre}\n        {lab}: {{\n"
           f"            {loop}\n                {inner}\n            }}{' while (0);' if loop in ('do {',) else ''}\n            {v} += 1;\n            {end_pre}\n        }}\n"
           f"{rng.choice(['', '    ', '        '])}if ({cond.split(' < ')[0]} < {tailn}) goto {lab};\n    }}\n}}\n")
    if rng.random() < .15:
        src = src.replace("    s32 temp;\n", "    s32 temp;\n    /* c */\n", 1)
    if rng.random() < .1:
        src += common.c_text(rng, 3)
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"row_loop_param_copies.variants": generate}
