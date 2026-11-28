"""Generators for identical_tail_store_mode (tests/module_diff.py): state-machine arms ending in a float-zero store and a shared goto."""

LHS = ["((T *) G)->f", "p->x", "a[1]", "g_val", "*q", "foo(1)->y", "foo(2)", "s.t"]


def arm(rng, lhs, label):
    fence = "do { call(); } while (0);" * (rng.random() < .4)
    zero = rng.choice(["0.0f", "0.0", "0.0f", "0"])
    return f"{rng.choice(['', 'L1:', 'case 3:', 'default:'])} {fence} {lhs} = {zero};{rng.choice([' ', chr(10)])}goto {label};"


def source(rng):
    lhs = rng.choice(LHS)
    arms = []
    for _ in range(rng.randint(2, 4)):
        arms.append(arm(rng, lhs if rng.random() < .95 else rng.choice(LHS), rng.choice(["block_63"] * 12 + ["b2"])))
    body = "\n    ".join(arms)
    wrap = body
    return rng.choice(["", "// c\n"]) + "void f(int x) {\n    " + wrap + "\n    block_63: return;\n}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"identical_tail_store_mode.variants": args}
