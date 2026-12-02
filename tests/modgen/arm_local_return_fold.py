"""Generators for arm_local_return_fold (tests/module_diff.py): the float-clamp function of tests/test_arm_local_return_fold.py with
random chains, arm locals, identical-return tests and packed returns."""
from decomprepair import arm_local_return_fold as a


def source(rng):
    name = rng.choice(["f"] * 14 + ["A::f"])
    lit = lambda: rng.choice(["0.0f", "0.0", "1", "-1.5f", "2.", "0"])
    chain = f"G1 = (G0 = {lit()});" if rng.random() < .8 else rng.choice(["G1 = G0 = 0.0f;", "G1 = (G0 = x);", "G1 = ( G0 = 0.0f ) ;"])
    arm_a = rng.choice(["x = (q[0] - d) / d;\n        y = (q[1] - d) / d;\n        G0 = x;\n        G1 = y;", "x = q[0];\n        G0 = x;", "y = 1;"])
    arm_b = rng.choice(["v = 0.0f;\n        G2 = 0.0f;", "x = 2;\n        G2 = x;", "y = 2;"])
    arm_c = rng.choice(["x = (q[2] - d) / d;\n        v = q[3] / d;\n        G2 = x;", "x = 5;\n        v = x;", "G2 = y;", "x = x + 1;"])
    decls = "\n".join(f"    {rng.choice(['f32', 'f32', 'float', 'int', 's32'])} {v};" for v in rng.sample(["x", "y", "v"], rng.randint(1, 3)))
    if rng.random() < .1:
        decls += "\n    f32 x_arm;"
    between = rng.choice(["y = G1;\n    G2 = v;", "G2 = x;", "x = 1;", "", "y = G1; if (x) y = 2;"])
    mask = rng.choice(["0xFF", "0xff", "255", "0xFFFF"])
    shift = rng.choice(["8", "16", "7"])
    ret = f"return (({{a}} & {mask}) << {shift}) | ({{b}} & {mask});"
    packed = rng.random() < .5
    if packed:
        tail = ("    {\n        s32 high = (0xFF << ((s32) G0)) & (0xFF >> (7 - ((s32) G1)));\n"
                "        s32 low = (0xFF << ((s32) G2)) & (0xFF >> (7 - ((s32) y)));\n        "
                + rng.choice([ret.format(a="high", b="low"), ret.format(a="high", b="high"), "return high | low;"]) + "\n    }")
        if rng.random() < .3:
            tail = tail.replace("s32 low", "u32 low")
    else:
        r = rng.choice(["((high & 0xFF) << 8) | (low & 0xFF)", "x", "((high & 0xFF) << 8) | (low & 0xFF)"])
        r2 = r if rng.random() < .8 else "y"
        cond = rng.choice(["k", "!k", "k + 1", "k;"][:3])
        tail = f"    if ({cond}) {{\n        return {r};\n    }} else {{\n        return {r2};\n    }}"
    d1 = rng.choice(["d == 0.0f", "d == 1.0f", "k"])
    src = f"""extern volatile f32 G0;
extern volatile f32 G1;
extern volatile f32 G2;
s32 {name}(void *p, f32 *q, s32 k) {{
{decls}
    f32 d = *(f32 *) p;
    if (d == 0.0f) {{
        {chain}
    }} else {{
        {arm_a}
    }}
    if ({d1}) {{
        {arm_b}
    }} else {{
        {arm_c}
    }}
    {between}
{tail}
}}
"""
    if rng.random() < .1:
        src = src.replace("    }\n}\n", "    }\n    return 0;\n}\n")
    return [src, name if rng.random() < .96 else "g"]


FUNCTIONS = {f"arm_local_return_fold.{n}": source for n in
             ("variants", "chain_variants", "arm_variants", "fold_variants", "collapse_variants", "combined")}
