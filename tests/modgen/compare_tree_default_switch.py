"""Generators for compare_tree_default_switch: m2c's nested-if compare tree with a `goto` into a sibling arm as the default."""


def tree(rng, v, lo, hi, depth, state):
    """A balanced compare tree over the constants lo..hi: leaves hold statements or `goto other;`."""
    if lo >= hi or depth > 3:
        k = lo
        state["n"] += 1
        return rng.choice([f"{{ x{state['n']} = {k}; }}", "{ goto other; }", "{ }", f"{{ goto other; }}"])
    mid = (lo + hi) // 2
    cmp = rng.choice([f"{v} >= {mid + 1}", f"{v} < {mid + 1}", f"{v} == {mid}", f"{v} != {mid}", f"{v} > {mid}"])
    a = tree(rng, v, lo, mid, depth + 1, state)
    b = tree(rng, v, mid + 1, hi, depth + 1, state)
    return f"if ({cmp}) {a} else {b}"


def fn(rng):
    v = rng.choice(["v", "kind"])
    lo = rng.choice([1, 2, 0])
    hi = lo + rng.randint(3, 6)
    state = {"n": 0}
    body = tree(rng, v, lo, hi, 0, state)
    k = rng.choice([2, 3])
    shape = rng.randint(0, 2)
    if shape == 0:
        text = (f"    if ({v} != {k}) {{\n        if ({v} >= {k + 1}) {{\n            if ({v} != {k + 1}) {{\n                if ({v} != {k + 2}) {{ goto other; }}\n                D\n"
                f"            }} else {{ C }}\n        }} else {{ other: A }}\n    }} else {{ B }}\n")
        text = text.replace(" D\n", " y = 4;\n").replace("{ C }", "{ y = 3; }").replace("{ A }", "{ y = 1; }").replace("{ B }", "{ y = 2; }").replace(" A ", " y = 1; ").replace("other: y", "other: y")
    elif shape == 1:
        text = f"    {body}\n    other:\n    y = 9;\n"
    else:
        text = f"    if ({v} == {k}) {{ y = 2; }} else if ({v} == {k + 1}) {{ y = 3; }} else {{ if ({v} >= {k + 5}) {{ goto other; }} y = 4; }}\n    other: y = 1;\n"
    sw = rng.choice(["", "", "    switch (v) { case 1: a = b; default: break; }\n    c = a;\n"])
    return f"void f(s32 {v}) {{\n    s32 y;\n    s32 a;\n    s32 b;\n    s32 c;\n{sw}{text}}}\n"


def args(rng):
    src = fn(rng)
    if rng.random() < .1:
        src = src.replace("goto", "go to", 1)
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"compare_tree_default_switch.variants": args}
