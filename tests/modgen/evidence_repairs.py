"""Generators for evidence_repairs: table slot loads, u32 subtraction reuse, and guarded early returns."""
from . import common


def table_part(rng):
    row, tab, idx = rng.choice([("row", "tbl", "i"), ("p", "table", "n")])
    parts = [f"    u8 *{row};", f"    s32 {idx};"]
    pre = rng.choice([f"    {idx} = f(1);", f"    {idx} = 2;\n    use(3);", "    use(1);", f"    {idx} = 4;\n    {idx}++;"])
    use = f"    {row} = {tab}[{idx}] + {rng.choice(['1', 'k', '8'])};\n    out({tab}[{idx}]);"
    if rng.random() < .1:
        use = f"    {tab}[0] = 1;\n" + use
    return "\n".join(parts) + "\n" + pre + "\n" + use, tab


def sub_part(rng):
    t = rng.choice(["s32", "int"])
    return (f"    {t} t;\n    u32 a = x;\n    a - b;\n" + rng.choice(["    t = 5;", "    use(t);", "    t = g();"]))


def guard_part(rng):
    ret = rng.choice(["return 1;", "return 0;", "return;"])
    inner = rng.choice(["    work();\n    ", "    if (y) { w(); }\n    ", "    case 1: w();\n    ", ""])
    return f"    if (x > {rng.randint(0, 9)}) {{\n{inner}{ret}\n    }}\n    {rng.choice(['return 2;', 'return 3;'])}"


def source(rng):
    kind = rng.choice(["t", "t", "s", "g", "g", "mix"])
    tab = "tbl"
    pieces = []
    if kind in ("t", "mix"):
        p, tab = table_part(rng)
        pieces.append(p)
    if kind in ("s", "mix"):
        pieces.append(sub_part(rng))
    if kind in ("g", "mix"):
        pieces.append(guard_part(rng))
    if rng.random() < .1:
        pieces.insert(0, "    volatile int v;")
    return "int f(int x) {\n" + "\n".join(pieces) + rng.choice(["\n}\n", "\n}", "\n}"])


def args(rng):
    header = rng.choice(["extern u8 *tbl[8];", "extern u8 *table[4];", "extern u8 *tbl;", ""])
    return [source(rng), rng.choice(["f"] * 9 + ["z"]), header]


FUNCTIONS = {"evidence_repairs.variants": args}
