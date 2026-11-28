"""Generators for ternary_clamp_split: `v = COND ? v : D;` at the top of a function, with later reads and decl variants."""


def args(rng):
    v = rng.choice(["idx", "frame", "n"])
    lim = rng.choice(["n2", "10", "limit", "0x20"])
    cond = rng.choice([f"{v} < {lim}", f"({v} < {lim})", f"{v} >= {lim}", f"{v} != 3", f"{v} == {lim}", f"{lim} > {v}", f"{v} <= {lim}"] * 4
                      + [f"foo({v})", f"{v}++ < 4", "x < y", f"a && {v} <= {lim}", f"{v} = 2"])
    d = rng.choice(["0", "-1", "dflt", "0x10u"])
    a, b = rng.choice([(v, d)] * 4 + [(d, v)] * 4 + [(v, v), (d, d)])
    ind = rng.choice(["    ", "  ", "\t"])
    ty = rng.choice(["s32", "int", "unsigned int", "u8", "s16"] * 3 + ["float", "const int", "static short"])
    decl = rng.choice([f"{ty} {v};"] * 8 + [f"{ty} k, {v};", f"{ty} *{v};", f"{ty} {v} = 3;", f"{ty} k = 1, {v};", f"{ty} {v}[2];", ""])
    stmt = f"{ind}{v} = {cond} ? {a} : {b};"
    reads = [f"foo({v});", f"bar({v}, 1);", f"x = {v} + 1;", f"baz({v});", "baz();"]
    tails = reads if rng.random() < .85 else [f"{v} = 5;", f"p = &{v};", f"{v}++;", f"{v}_clamped = 1;"]
    tail = [ind + rng.choice(tails) for _ in range(rng.randint(0, 3))]
    lines = [f"{ind}{decl}" if decl else "", stmt] + tail
    if rng.random() < .12:
        lines = [f"{ind}{decl}" if decl else "", f"{ind}if (q) {{", stmt, f"{ind}}}"] + tail
    src = "void f(int q) {\n" + "\n".join(l for l in lines if l) + "\n}\n"
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"ternary_clamp_split.variants": args}
