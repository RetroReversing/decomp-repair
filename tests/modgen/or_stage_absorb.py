"""Generators for or_stage_absorb (tests/module_diff.py): `t = A | B; w = a | (t | C);` byte replication chains."""


def term(rng):
    if rng.random() < .93:
        return rng.choice(["(a << 0x18)", "(a << 0x10)", "(a << 8)", "a", "b", "(b << 4)", "0xFF", "c", "(a)", "((a << 2))"])
    return rng.choice(["(a << 0x18)", "(a << 0x10)", "(a << 8)", "a", "b", "(b << 4)", "0xFF", "c", "(a)", "((a << 2))", "f(a)", "(a ? 1 : 2)",
                       "(a == 1)", "x++"])


def chain(rng, parts, extra=None):
    items = list(parts)
    if rng.random() < .4 and len(items) > 2:
        k = rng.randint(0, len(items) - 2)
        items[k:k + 2] = ["(" + " | ".join(items[k:k + 2]) + ")"]
    return " | ".join(items)


def source(rng, name):
    t = rng.choice(["t", "temp", "u"])
    xs = [term(rng) for _ in range(rng.choice([2, 2, 3]))]
    ys = [term(rng) for _ in range(rng.choice([1, 2, 2]))]
    pos = rng.randint(0, len(ys))
    ys.insert(pos, t)
    ycode = chain(rng, ys)
    if rng.random() < .3:
        ycode = "(" + ycode + ")"
    d = rng.choice(["w", "w", "w", "w", "p->w", "q.v", "t", "out"])
    mid = rng.choice(["", "", "z = 1;\n    "])
    use = rng.choice(["", "", "", "", "", f"r = {t};\n    ", f"{t} = 0;\n    "])
    decl = rng.choice([f"u32 {t};", f"s32 {t};", f"u32 {t};", f"u32 {t};", ""])
    pad = rng.choice(["", "", "volatile int v;"])
    return (f"void {name}(u32 a, u32 b) {{\n    {decl}\n    u32 w;\n    u32 c;\n    {pad}\n    {t} = {chain(rng, xs)};\n    {mid}{d} = {ycode};\n    {use}return;\n}}\n")


def args(rng):
    return [source(rng, "f"), rng.choice(["f"] * 19 + ["g"]), rng.choice(["", "x"])][:rng.choice([2, 3])]


FUNCTIONS = {"or_stage_absorb.variants": args}
