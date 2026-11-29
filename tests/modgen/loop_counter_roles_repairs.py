"""Generators for loop_counter_roles_repairs: m2c-style counter loops (do/while, goto, while, for) sharing counters, and the guarded reuse rows."""
from . import common

PRELUDE = "typedef int s32;\ntypedef short s16;\ntypedef unsigned char u8;\nextern s32 reader(void *, s32);\nextern u8 A[], B[], C[];\n"
NAMES = ["f", "g"]


def loop(rng, v, tab, n, kind=None):
    kind = kind or rng.choice(["do", "do", "goto", "while", "for"])
    init = rng.choice([f"    {v} = 0;\n"] * 30 + [f"    {v} = n;\n", "    n = 1;\n", f"    {v} = 0;\n    if (n) {{\n        n = 1;\n    }}\n", ""])
    step = rng.choice([f"{v} += 1;"] * 20 + [f"{v}++;", "n += 1;", f"{v} = {v} + 1;"])
    test = rng.choice([f"{v} < {n}"] * 30 + ["n < 3", f"{v}"])
    body = rng.choice([f"{tab}[{v}] = reader({tab}, 1);"] * 20 + [f"{tab}[{v}] = reader(&{v}, 1);", f"{tab}[{v}] = 1;"])
    if kind == "do":
        return f"{init}    do {{\n        {body}\n        {step}\n    }} while ({test});\n"
    if kind == "goto":
        lab = f"loop_{rng.randint(1, 99)}"
        return f"{init}{lab}:\n    {body}\n    {step}\n    if ({test}) {{\n        goto {lab};\n    }}\n"
    if kind == "while":
        return f"{init}    while ({test}) {{\n        {body}\n        {step}\n    }}\n"
    return f"    for ({v} = 0; {test}; {step[:-1]}) {{\n        {body}\n    }}\n"


def source(rng, name):
    nv = rng.randint(2, 4)
    vars_ = ["i", "j", "k", "m"][:nv]
    types = [rng.choice(["s32"] * 6 + ["s16", "u8"]) for _ in vars_] if rng.random() < .3 else ["s32"] * nv
    decls = "".join(f"    {t} {v};\n" for t, v in zip(types, vars_))
    body = ""
    for _ in range(rng.randint(2, 5)):
        v = rng.choice(vars_)
        body += loop(rng, v, rng.choice("ABC"), rng.randint(2, 8))
        r = rng.random()
        if r < .06:
            body += f"    A[0] = {rng.choice(vars_)};\n"
        elif r < .08:
            body += "    __asm__(\"nop\");\n"
    if rng.random() < .25:
        body += f"    A[1] = {rng.choice(vars_)};\n"
    return PRELUDE + f"\nvoid {name}(s32 n) {{\n{decls}\n{body}}}\n"


GUARD = """
void {nm}(void) {{
    u32 first;
    u32 second;
    first = load();
    second = consume(first);
    publish(second);
    first = 0;
    ready();
    if (count1) {{
        do {{
            put(first);
            first += 1;
        }} while (first < count1);
    }}
    second = 0;
    if (count2) {{
        do {{
            put(second);
            second += 1;
        }} while (second < count2);
    }}
}}
"""


def rows(rng):
    out = [("r", "move $s1, $zero", "move $a2, $zero"), ("r", "addiu $s1, $s1, 1", "addiu $a2, $a2, 1"), ("r", "sltu $v0, $s1, $v0", "sltu $v0, $a2, $v0")]
    if rng.random() < .15:
        out[1] = ("r", "addiu $s1, $s1, 2", "addiu $a2, $a2, 1")
    if rng.random() < .1:
        out[2] = ("r", "sltu $v0, $s1, $v0", "sltu $v0, $a3, $v0")
    if rng.random() < .1:
        out = out[:-1]
    if rng.random() < .1:
        out.insert(0, (" ", "nop", "nop"))
    if rng.random() < .1:
        out[0] = ("r", "move $s2, $zero", "move $a2, $zero")
    return out


def args_variants(rng):
    return [source(rng, rng.choice(NAMES)), rng.choice(NAMES + ["zz"] * 0)]


def args_guard(rng):
    src = GUARD.format(nm="f")
    src = common.mutate(rng, src, [("second = 0;", "publish(first); second = 0;"), ("ready();", "publish(second);"), ("consume(first)", "consume(&first)"),
                                   ("u32 second;", "s32 second;"), ("while (second < count2)", "while (second < 3)"), ("if (count2) {", "if (count2) {\n        second = 1;")])
    return [src, rng.choice(["f"] * 15 + ["zz"]), rows(rng)]


FUNCTIONS = {"loop_counter_roles_repairs.variants": args_variants, "loop_counter_roles_repairs.guarded_reuse_variants": args_guard}
