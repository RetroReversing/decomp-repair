"""Generators for guarded_leaf_switch (tests/module_diff.py): byte globals read as `*(&D + i)`/`M2C_FIELD` and a compare tree of guarded leaves."""

V = "D_80003000"
BODIES = ["M2C_FIELD(&D_80002000, u8 *, {k}) = {k};", "M2C_FIELD(&D_80002000, s8 *, {k}) = 3;", "D_80001000 = {k};", "foo({k});", "if (i) {{\n    return;\n}}\n    x = {k};",
          "break;", "while (i) {{ i--; }}"]


def body(rng, k):
    return rng.choice(BODIES).format(k=k)


def leaf(rng, k, depth):
    n = rng.choice(["{k}"] * 20 + ["0x{k}"] * 3 + ["0{k}"]).format(k=k)
    ret = rng.choice(["return;", "{ return; }", "return;", "return 1;"])
    return f"if ({V} != {n}) {ret}\n{body(rng, k)}\n"


def tree(rng, values, depth):
    """A compare tree over `values` (sorted): leaves, `!=` splits and `>=`/`<` splits."""
    if len(values) == 1 or rng.random() < .15:
        return leaf(rng, values[0], depth) if len(values) == 1 else leaf(rng, values[0], depth)
    k = rng.random()
    if k < .45 and len(values) >= 2:
        mid = rng.choice(values)
        rest = [v for v in values if v != mid]
        lo, hi = [v for v in rest if v < mid], [v for v in rest if v > mid]
        left = tree(rng, rest, depth + 1) if rest else leaf(rng, mid, depth)
        return f"if ({V} != {mid}) {{\n{left}}} else {{\n{body(rng, mid)}\n}}\n"
    cut = rng.choice(values[1:])
    lo, hi = [v for v in values if v < cut], [v for v in values if v >= cut]
    op = rng.choice([">=", ">=", "<"])
    a, b = (hi, lo) if op == ">=" else (lo, hi)
    return f"if ({V} {op} {cut}) {{\n{tree(rng, a, depth + 1)}}} else {{\n{tree(rng, b, depth + 1)}}}\n"


def args(rng):
    name = rng.choice(["func_80000000"] * 9 + ["g"])
    vals = sorted(rng.sample(range(1, 7), rng.randint(2, 5)))
    guard = rng.random() < .6
    decls = "extern u8 D_80001000;\n" + ("extern M2C_UNK D_80002000;\n" if rng.random() < .85 else "extern u8 D_80002000;\n") + "extern s16 D_80003000;\n"
    if rng.random() < .1:
        decls += "extern M2C_UNK D_80004000;\n"
    pre = ""
    if rng.random() < .8:
        pre = rng.choice(["    do {\n        *(&D_80002000 + i) = 0xFF;\n        i += 1;\n    } while (i < 6);\n", "    *(&D_80002000 + (i * 0x10)) = (s16) (s32) x;\n",
                          "    *(&D_80002000 + 2) = (u16) x;\n", "    y = *(&D_80002000 + i);\n", "    D_80002000 = 0;\n", "    z = (u8) M2C_FIELD(&D_80002000, u8 *, 3);\n"])
    t = tree(rng, vals, 0)
    t = "".join("    " + line + "\n" for line in t.splitlines())
    core = f"    if (D_80001000 == {rng.choice(['1', '0x1', '2'])}) {{\n{t}    }}\n" if guard else t
    core = core.replace(f"{V} != {vals[0]})", f"{V} != D_80001000)") if guard and rng.random() < .5 else core
    tail = rng.choice(["", "", "", "    D_80001000 = 0;\n"])
    src = f"{decls}\nvoid {name}(s32 x) {{\n    s32 i;\n    s32 y;\n    s32 z;\n\n    i = 0;\n{pre}{core}{tail}}}\n"
    if rng.random() < .3:
        # the second pass: a source already holding the arrays
        src = src.replace("M2C_UNK D_80002000;", "u8 D_80002000[];")
    return [src, name if rng.random() < .95 else "other"]


FUNCTIONS = {"guarded_leaf_switch.variants": args}
