"""Generators for merge_disjoint_temporaries: m2c's per-value temporaries (`temp_s0`, `temp_s0_2`, ...) with fences, loops and spoilers."""
NAME = "f"


def stmt_set(rng, v, k, kind, prev=None):
    r = rng.random()
    if kind in ("s16", "s8"):
        rhs = rng.choice([f"M2C_FIELD(arg0, {kind} *, 8)", f"*({kind} *) arg0", f"({kind}) (arg0 + 1)", "g(arg0, 1)", f"M2C_FIELD(arg0, s32 *, 8)"])
    elif prev and r < .25:
        rhs = f"g({prev}, {k})"
    else:
        rhs = rng.choice([f"g(arg0, {k})", f"arg0 + {k}", f"M2C_FIELD(arg0, s32 *, {k})"])
    s = f"{v} = {rhs};"
    if rng.random() < .55:
        s = f"do {{ {s} }} while (0);"
    return s


def args(rng):
    base = rng.choice(["temp_s0", "var_s0", "temp_a1", "temp_v0"])
    n = rng.randint(2, 4)
    names = [base] + [f"{base}_{i}" for i in range(2, n + 1)]
    kinds = []
    for i in range(n):
        kinds.append(rng.choice(["s32"] * 6 + ["s16", "s8", "u32"]) if i else rng.choice(["s32", "s32", "s32", "s16"]))
    if rng.random() < .5:
        kinds = [kinds[0]] * n
    decl = "".join(f"    {k} {nm};\n" for k, nm in zip(kinds, names))
    extra_base = rng.choice(["temp_a2", "temp_a1"]) if rng.random() < .25 else None
    body = []
    prev = None
    for i, (nm, k) in enumerate(zip(names, kinds)):
        body.append("    " + stmt_set(rng, nm, i + 1, k, prev if rng.random() < .5 else None))
        body.append(f"    h({nm}, {i + 10});")
        if rng.random() < .15 and i:
            body.append(f"    h({names[i - 1]}, 0);")
        if rng.random() < .1:
            body.append(f"    h(&{nm}, 0);")
        prev = nm
    if rng.random() < .2:
        body.append(f"    h({names[0]}, {names[-1]});")
    if extra_base:
        decl += f"    s32 {extra_base};\n    s32 {extra_base}_2;\n"
        body.append(f"    {extra_base} = g(arg0, 7);\n    h({extra_base}, 1);\n    {extra_base}_2 = g(arg0, 8);\n    h({extra_base}_2, 2);")
    shape = rng.random()
    if shape < .18:
        body = ["    for (i = 0; i < 4; i++) {"] + ["    " + b for b in body] + ["    }"]
        decl += "    s32 i;\n"
    elif shape < .26:
        body = ["    do {"] + body + ["    } while (arg0 != 0);"]
    elif shape < .32:
        body = ["top:"] + body + ["    if (arg0) goto top;"]
    elif shape < .36:
        body.insert(1, "    if (arg0) { return; }")
    src = f"s32 g(s32, s32);\nvoid h(s32, s32);\nvoid {NAME}(s32 arg0) {{\n{decl}" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("void f(", "#define X 1\nvoid f(", 1)
    return [src, rng.choice([NAME] * 20 + ["zz"])]


FUNCTIONS = {"merge_disjoint_temporaries.variants": args}
