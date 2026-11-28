"""Generators for flatten_inverted_if_ladder (tests/module_diff.py)."""
from . import common

NAMES = ["f", "func_80004000", "step"]


def source(rng, name):
    blocks = []
    for _ in range(rng.randint(1, 14)):
        lhs = rng.choice(["x", "state /* c */", "p->mode", "  v  "])
        rhs = rng.choice(["0", "5", "0x10", "1u", "2L"])
        cond = rng.choice(["x != 0", "ready() && ok", "a == b"])
        extra_outer = rng.choice(["", "", "", "", "", " side();"])
        inner_else = rng.choice([" else { clear(); break; }", " else { clear(); }", " else { clear(); }", ""])
        outer_else = rng.choice([" else { found(); }", " else { ok(); }", " else { ok(); }", ""])
        bad_in = rng.choice(["", "", "", "", "", "", " label: ", " goto err;", " case 1:", " a ? b : c;", " ns::x;"])
        unbraced = rng.random() < 0.06
        if unbraced:
            blocks.append(f"    if ({lhs} != {rhs}) {{ if ({cond}) error(); else clear(); }}{outer_else}")
        else:
            blocks.append(
                f"    if ({lhs} != {rhs}) {{{extra_outer} if ({cond}) {{ error();{bad_in} }} "
                f"{inner_else.strip()} {extra_outer}}}{outer_else}"
            )
    if rng.random() < 0.05:
        blocks.append("    __LINE__;")
    if rng.random() < 0.1:
        blocks.append(f"    {common.c_text(rng, 3)}")
    return f"void {name}(int x) {{\n" + "\n".join(blocks) + "\n}\n"


def args(rng):
    name = rng.choice(NAMES)
    fn = name if rng.random() < 0.93 else "other"
    src = source(rng, fn)
    r = rng.random()
    if r < 0.25:
        return [src, name]
    if r < 0.30:
        return [src, name, None]
    hdr = rng.choice(["", "", "#define error() other()", "#undef clear", "#define OTHER 1", "/* __COUNTER__ */"])
    return [src, name, hdr]


FUNCTIONS = {"flatten_inverted_if_ladder.variants": args}
