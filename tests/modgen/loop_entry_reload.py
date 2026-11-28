"""Generators for loop_entry_reload (tests/module_diff.py): the module's own example, varied."""
from . import common

NAMES = ["f", "func_80001000", "split_line"]


def guard_block(rng, ind, v, expr, consts, same):
    body = f"{ind*2}{v} = {expr};\n" + "".join(f"{ind*2}{c}\n" for c in consts)
    other = body if same else body.replace(expr, "*q", 1)
    return f"{ind}if (limit) {{\n{body}{ind}}} else {{\n{other}{ind}}}\n"


def source(rng, name):
    ind = rng.choice(["    ", "  ", "\t"])
    v = rng.choice(["v", "val", "c"])
    ptr = rng.choice(["p", "ptr"])
    expr = rng.choice([f"*{ptr}", f"*{ptr}", f"*({ptr})", f"{ptr}[0]", f"{ptr}[i]", f"{ptr}->x", f"{ptr}++"])
    consts = rng.choice([["n = 0;"], ["n = 0;"], ["n = 0;", "m = -1;"], [], ["n = k;"]])
    consts_tail = consts if rng.random() < .9 else consts[::-1]
    cond = rng.choice([f"{v} != 0", v, v, f"{v} != 1", "x"])
    base = rng.choice(["buf", "tbl"])
    outer = rng.choice([f"if ({base}[0] != 0) {{", f"if (*{base}) {{", f"if ({base}) {{", f"if ({v} != 0) {{", f"if (*{ptr}) {{", f"if (limit > 3) {{", "{"])
    pre_assign = rng.choice([f"{ptr} = {base};", f"{ptr} = &{base};", f"{ptr} = other;", ""])
    plain = rng.random() < .55
    if plain:
        entry = f"{ind*2}{v} = {expr};\n" + "".join(f"{ind*2}{c}\n" for c in consts)
    else:
        entry = guard_block(rng, ind * 2, v, expr, consts, rng.random() < .85)
    inner = rng.choice(["P(k, n);", "k = v;\n        P(k, n);", f"{ptr} += 1;", "if (k) { continue; }", "for (;;) { if (k) { continue; } break; }"])
    loop = (f"{ind*2}do {{\n{ind*3}{inner}\n{ind*3}{ptr} += 1;\n{ind*3}{v} = {expr};\n" + "".join(f"{ind*3}{c}\n" for c in consts_tail)
            + f"{ind*2}}} while ({cond});\n")
    after = rng.choice(["", f"  Q({ind});\n", "  n = 3;\n", "  m = n;\n"])
    # a while loop whose tail repeats the constants written before it
    w = ""
    if rng.random() < .35:
        cs_ = rng.choice([["a = 0;"], ["a = 0;", "b = 1;"]])
        w = "".join(f"  {c}\n" for c in cs_) + "  while (x < 3) {\n    use(x);\n" + "".join(f"    {c}\n" for c in (cs_ if rng.random() < .85 else cs_[:1])) + "  }\n"
    return (f"void {name}(s8 *out, s32 limit) {{\n  s8 buf[0x208];\n  s8 *{ptr};\n  s32 {v};\n  s32 n;\n  {pre_assign}\n"
            f"{ind}{outer}\n{entry}{loop}{ind}}}\n{w}{after}}}\n").replace("{ind}", ind)


def variants(rng):
    name = rng.choice(NAMES)
    return [source(rng, name if rng.random() < .97 else "zz"), name]


FUNCTIONS = {"loop_entry_reload.variants": variants}
