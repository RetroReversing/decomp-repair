"""Generators for lockstep_cursor_index: cursor pointers stepped with a counter through tables, in the three start shapes, with spoilers."""
from . import common

NAME = "f"


def pick(rng, good, bad, p=.85):
    return rng.choice(good) if rng.random() < p else rng.choice(bad)


def loop_text(rng):
    ptrs = rng.sample(["bb", "cc", "dd"], rng.randint(1, 3))
    k = rng.choice(["k", "k", "ix"])
    style = rng.choice(["table", "zero", "stride"])
    step = "1" if style != "stride" else rng.choice(["step", "2"])
    pstep = step if rng.random() > .1 else "3"
    tabs = {"bb": "D_B", "cc": "D_C", "dd": "D_D"}
    if style == "table":
        decls = "".join(f"        u32 *{p} = {tabs[p]} + {k};\n" if rng.random() < .8 else f"        u32 *{p} = &{tabs[p]}[{k}];\n" for p in ptrs)
        zero = ""
    elif style == "zero":
        decls = "".join(f"        {p} = {tabs[p]};\n" for p in ptrs)
        zero = f"        {k} = 0;\n" if rng.random() > .1 else ""
    else:
        decls = "".join(f"        u16 *{p} = {tabs[p]} + {k};\n" for p in ptrs)
        zero = ""
    uses = []
    for p in ptrs:
        uses.append(pick(rng, [f"D_A[i] = (*{p} << 7) + 1;", f"*{p} = {k} + 1;", f"x += *{p};"],
                         [f"x += g({p});", f"x += *{p}++;", f"x += {p}[1];", f"x = 2 * *{p};"], .88))
    steps = [f"{p}++;" if pstep == "1" else f"{p} += {pstep};" for p in ptrs]
    kstep = f"{k}++;" if step == "1" else f"{k} += {step};"
    steps.append(kstep)
    if rng.random() < .5:
        rng.shuffle(steps)
    between = ""
    if rng.random() < .1:
        pos = rng.randint(1, len(steps) - 1) if len(steps) > 1 else 0
        steps.insert(pos, f"x += *{ptrs[0]};")
    if rng.random() < .08:
        steps.insert(rng.randint(0, len(steps)), f"{k} += 5;")
    kind = rng.choice(["do", "do", "while", "for"])
    body = "".join(f"            {s}\n" for s in uses + ["i++;"] + steps)
    inner = f"            u32 x = 0;\n" if rng.random() < .3 else ""
    if kind == "do":
        loop = f"        do {{\n{inner}{body}        }} while (i < n);\n"
    elif kind == "while":
        loop = f"        while (i < n) {{\n{inner}{body}        }}\n"
    else:
        loop = f"        for (; i < n;) {{\n{inner}{body}        }}\n"
    after = pick(rng, [""], [f"        D_A[0] = *{ptrs[0]};\n", f"        {ptrs[0]} = D_B;\n"], .88)
    pre_decl = "".join(f"    u32 *{p};\n" for p in ptrs) if (style == "zero" or rng.random() < .15) else ""
    return pre_decl, f"    {{\n{decls}{zero}        i = 0;\n{loop}{after}    }}\n"


def args(rng):
    pre, blk = loop_text(rng)
    src = f"void {NAME}(u32 k, u32 n, u32 ix, u32 step) {{\n    u32 i;\n    s32 x;\n{pre}{blk}"
    if rng.random() < .25:
        src += loop_text(rng)[1]
    src += "}\n"
    if rng.random() < .08:
        src = common.mutate(rng, src, [("}\n    {", "}\n    foo(k);\n    {"), ("i = 0;", "i = 0; k = i;"), ("do {", "do { lbl:")])
    return [src, rng.choice([NAME] * 20 + ["zz"])]


FUNCTIONS = {"lockstep_cursor_index.variants": args}
