"""Generators for retry_goto_scope_repairs (tests/module_diff.py): m2c's skip-join before a retry goto, and bare backward gotos."""


def args(rng):
    v, t = "V", "T"
    cond = rng.choice([f"({v} == cur)", f"{v} == cur", f"(({v} == (cur)))", f"{v} == cur == 1", f"{v} <= cur", f"{v}.x == cur", f"{v}==cur"])
    step = rng.choice(["+ 1", "- 1", "+ 0x10", "+1", "-  2", "* 2"])
    t_step = step if rng.random() < .93 else rng.choice(["+ 3", "- 1"])
    retry = rng.choice(["!(!(g(v, 1)))", "!(!(a < b))", "!(c)", "!(!(x) && y)", "g(v)", "! ( ! (a))"])
    join = rng.choice(["next", "next", "join"])
    label_use = rng.choice(["next", "next", "other"]) if rng.random() < .1 else join
    extra = rng.choice(["", "", "        if (q) goto next;\n"]) if rng.random() < .3 else ""
    skip = (f"        if {cond} {{ {t} = {v} {step}; goto {join}; }}\n"
            f"        {t} = {v} {t_step};\n        if ({retry}) goto retry;\n{extra}        {label_use}:\n        {v} = {t};\n        if ({t} >= 8) break;\n")
    skip = skip.replace(f"{t} = {v} {step};", f"{t} = {v} {step};", 1)
    pre = rng.choice(["retry:\n", "retry:\n", "    retry: h();\n", "    zzz:\n"])
    loops = rng.choice([f"    for (;;) {{\n{skip}    }}\n", f"    while (1) {{\n{skip}    }}\n", f"    do {{\n{skip}    }} while (c);\n"])
    wraps = rng.choice(["", "    if (c) goto retry;\n", "    else goto retry;\n", "    do goto retry; while (0);\n", "    goto retry;\n", "    do { goto retry; } while (0);\n"])
    src = f"void f(void)\n{{\n{pre}{loops}{wraps}}}\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n#if 1\n", 1)
    return [src, rng.choice(["f"] * 19 + ["other"]), rng.choice(["mips"] * 18 + ["arm", "x86"])]


FUNCTIONS = {"retry_goto_scope_repairs.variants": args}
