"""Generators for call_span_locals (tests/module_diff.py): tile-loader calls whose arguments hold `i * W` / `i << S` and the far corner in one of its spellings."""

FAR = ["{i} * {w} + {w1}", "{i} * {w} + {w} - 1", "({i} * {w} + {w}) - 1", "(({v} + 1) * {w}) - 1", "({v} + 1) * {w} - 1", "({i} * {w}) + {w1}", "{i}*{w}+{w1}", "{i} * {w} + 3", "x"]


def call(rng):
    n = rng.randint(1, 3)
    width = rng.choice([2, 4, 8, 16, 32, 64, 1, 0x10])
    ws = rng.choice([str(width), hex(width), "0" + str(width) if rng.random() < .1 else str(width)])
    shift = rng.choice([None, None, 1, 2, 3, 5])
    near, far = [], []
    for k in range(n):
        v = rng.choice(["s", "t", "u", "col"])
        w = width
        if shift is not None and rng.random() < .4:
            near.append(f"{v} << {shift}")
            w = 1 << shift
            ws2 = str(w)
        else:
            near.append(f"{v} * {ws}")
            ws2 = ws
        form = rng.choice(FAR).format(i=v, v=v, w=ws2, w1=(int(ws2, 0) - 1) if ws2.isalnum() and not ws2.startswith("0") or ws2.startswith("0x") else 3)
        far.append(form)
    args = ["p"] + near + far
    if rng.random() < .3:
        rng.shuffle(args)
    sp = rng.choice([", ", ",", " , "])
    fn = rng.choice(["load", "if", "gSPTexture", "load"])
    return f"{fn}({sp.join(args)});"


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    stmts = []
    for _ in range(rng.randint(1, 3)):
        stmts.append(rng.choice(["    ", "\t", ""]) + call(rng))
        if rng.random() < .4:
            stmts.append("    x = 1;")
    pre = rng.choice(["", "", "    s16 span0;\n", "    int end0;\n"])
    sep = rng.choice(["\n", "\n", "\n    {\n"])
    src = f"void {name}(Gfx *p) {{\n{pre}{chr(10).join(stmts)}\n}}\n" if sep == "\n" else f"void {name}(Gfx *p) {{\n{pre}    y = 2;{chr(10)}{chr(10).join(stmts)}\n}}\n"
    return [src, name if rng.random() < .95 else "h", rng.choice(["", "", "extern void load();"])]


FUNCTIONS = {"call_span_locals.variants": args}
