"""Generators for guarded_increment_sink (tests/module_diff.py): `V = G + 1; if (G < N) { ... G = V; ... }` with copies, resets and identity helpers."""


def site(rng, g, v):
    decoy = rng.random() < .12
    read = rng.choice([g, g, g, f"(u8) {g}", f"(*((s32 *) (&{g})))", f"((u8) {g})"]) if not decoy else rng.choice([f"{g}[0]", f"{g} + k", f"x->{g}"])
    cond = rng.choice([f"{g} < 10", f"{g} < 10", f"({g}) < 10", f"{g} != 0"]) if not decoy else rng.choice([f"{v} < 10", "c"])
    pre = rng.choice(["", "", f"        a = sp23;\n        b = sp25;\n", f"        a = b;\n"]) if not decoy else f"        a = sp23;\n        a = 2;\n"
    store = rng.choice([f"{g} = {v};", f"{g} = {v};", f"{g}={v};"]) if not decoy else f"{g} = {v}+1;"
    post = rng.choice([f"        f(a, {v}, b);\n", f"        use({v});\n", "        f(a, 1, b);\n", f"        h(inline_fn2(a), {v});\n", ""])
    reset = rng.choice(["", "", f"        if ({v} == 10) {{ {g} = 0; }}\n", f"        if ({v} == 10) {{ {g} = 0; }}\n        w({v});\n"])
    if decoy:
        reset = rng.choice(["", f"        if (q) {{ {g} = 0; }}\n", f"        {g} = 5;\n"])
    pre_use = f"        {g} = 3;\n" if rng.random() < .05 else ""
    return (f"    {v} = {read} + 1;\n    if ({cond}) {{\n{pre_use}{pre}        {store}\n{post}{reset}    }}\n")


def args(rng):
    helper = rng.choice(["", "static u32 inline_fn2(u32 x) { return (u32) x; }\n", "inline u32 inline_fn2(u32 x) { return x; }\n", "static inline u32 inline_fn2(u32 x) { return (s32) x; }\n"])
    n = rng.choice([1, 1, 2, 3])
    names = [("gCount", "v"), ("gUsed", "v"), ("gMatrix", "w")][:rng.choice([1, 3])]
    body = "".join(site(rng, *rng.choice(names)) for _ in range(n))
    extra = rng.choice(["", "    use(v);\n", ""]) if rng.random() < .2 else ""
    decls = rng.choice(["    u32 v;\n    u32 w;\n    s32 a;\n    s32 b;\n", "    u32 v, w;\n    s32 a, b;\n", "    u32 v;\n    s32 a;\n    s32 b;\n"])
    dec_g = rng.choice(["", "    u8 gCount;\n"]) if rng.random() < .1 else ""
    src = f"{helper}void f(s32 sp23, s32 sp25)\n{{\n{decls}{dec_g}{body}{extra}}}\n"
    if rng.random() < .04:
        src = src.replace("{\n", "{\n    asm(\"nop\");\n", 1)
    return [src, rng.choice(["f"] * 19 + ["other"])]


FUNCTIONS = {"guarded_increment_sink.variants": args}
