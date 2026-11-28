"""Generators for arm_variable_share: two counted loops in the two arms of an `if`, each with counter and derived index."""
import random


def arm(rng, c, i, wide):
    init = rng.choice([f"{c} = 0;"] * 12 + [f"{c} = 1;", f"{c} = q;"])
    ixinit = rng.choice([f"{i} = {c} & 0xFFFF;"] * 12 + [f"{i} = (s32) {c} & 0xFF;", f"{i} = ({c});", f"{i} = {c};", f"{i} = 0;", f"{i} = {c} + 1;"])
    use = rng.choice([f"if ({wide}[{i}] > 3) {{ best = {i}; }}"] * 6 + [f"best = {i};", f"best = {c};"])
    tail = rng.choice([f"}} while ((u16) ++{c} < 9);", f"}} while (++{c} < 9);"])
    return f"{init}\n        do {{\n            {ixinit}\n            {use}\n        {tail}"


def src(rng):
    names = ["var_s0", "var_s0_2", "var_s5", "var_s5_2", "t", "u"]
    decls = rng.sample([f"{rng.choice(['s32', 's32', 'u32', 'u16'])} {n};" for n in names], 6)
    decls = [f"s32 {n};" for n in names]
    if rng.random() < .1:
        decls[1] = decls[1].replace("s32", "u32")
    c1, i1, c2, i2 = rng.choice([("var_s0", "var_s5", "var_s0_2", "var_s5_2")] * 5 + [("var_s0", "var_s5", "t", "u"), ("var_s0", "var_s0", "var_s0_2", "var_s0_2")])
    mid = ""
    if rng.random() < .1:
        mid = f"        {c2} = 4;\n"
    body = (f"    best = -1;\n    if (flag & 4) {{\n        {arm(rng, c1, i1, 'wide')}\n    }} else {{\n{mid}        {arm(rng, c2, i2, 'narrow')}\n    }}\n"
            + rng.choice(["", f"    best += {c2};\n", f"    best += {i1};\n"]))
    if rng.random() < .15:
        body += "    if (flag) {\n        var_s0 = 0;\n        x = var_s0;\n    } else {\n        var_s0_2 = 0;\n        x = var_s0_2;\n    }\n"
    s = f"s32 scan(u8 *mesh, s32 flag, s32 q) {{\n    " + "\n    ".join(decls) + f"\n    u16 *wide;\n    u8 *narrow;\n    s32 best;\n    s32 x;\n{body}    return best;\n}}\n"
    if rng.random() < .05:
        s = s.replace("best;", "best; volatile int z;", 1)
    return s


def args(rng):
    return [src(rng), rng.choice(["scan"] * 9 + ["other"])]


FUNCTIONS = {"arm_variable_share.variants": args}
