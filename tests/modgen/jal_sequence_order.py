"""Generators for jal_sequence_order (tests/module_diff.py): runs of call statements and the target's jal order."""

CALLEES = ["foo", "bar", "baz", "qux"]


def call(rng):
    callee = rng.choice(CALLEES + ["foo", "if"])
    args = rng.choice(["", "1", "a, b", "x = 3", "p++", "g(2)", "sizeof(int)", "a == b", "&s"])
    return f"    {callee}({args});"


def source(rng):
    lines = []
    for _ in range(rng.randint(2, 6)):
        lines.append(call(rng))
        if rng.random() < .15:
            lines.append("    x = y;")
        if rng.random() < .1:
            lines.append("")
    return "void f(int a) {\n" + "\n".join(lines) + "\n}\n"


def asm(rng, source_text):
    names = [c for c in CALLEES if c in source_text] or CALLEES[:2]
    seq = [rng.choice(names) for _ in range(rng.randint(1, 6))]
    if rng.random() < .8:
        seq = [n for n in names for _ in range(rng.randint(1, 2))]
        rng.shuffle(seq)
    return "\n".join(f"  jal {n}\n  nop" for n in seq) + (rng.choice(["", "\n jal"]))


def args(rng):
    s = source(rng)
    return [s, rng.choice(["f"] * 9 + ["g"]), asm(rng, s)]


FUNCTIONS = {"jal_sequence_order.variants": args}
