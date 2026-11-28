"""Generators for clamp_chain_expression (tests/module_diff.py): `t = E; if (t < lo) v = lo; else if (t > hi) v = hi; else v = t; dst = v;`."""
from . import common
from .wave3_m_common import func


def clamp(rng):
    t, v = rng.choice([("proposed", "selected"), ("t", "v"), ("a", "b")])
    expr = rng.choice(["w->selected + 1", "w->selected - 1", "x * 2", "f(x)", "x++", "w->a + w->b", "p->v", "x = 3", "a ? b : c", "x"])
    lo_op = rng.choice(["<"] * 4 + ["<=", ">"])
    hi_op = rng.choice([">"] * 4 + [">=", "<"])
    lo = rng.choice(["0", "1", "-1", "a + b", "f(0)", "w->min", "x ? 1 : 2"])
    hi = rng.choice(["w->count - 1", "10", "w->max", "g(1)", "x && y"])
    lo_arm = rng.choice([f"{v} = {lo};", f"{{ {v} = {lo}; }}", f"{{\n            {v} = {lo};\n        }}"])
    hi_arm = rng.choice([f"{v} = {hi};", f"{{ {v} = {hi}; }}"])
    last = rng.choice([f"{v} = {t};", f"{{ {v} = {t}; }}", f"{v} = x;"])
    dst = rng.choice(["w->selected", "out", "*p", "a[1]", "x == y", "z->f", "q > 1"])
    stmt = (f"    {t} = {expr};\n    if ({t} {lo_op} {lo}) {lo_arm}\n    else if ({t} {hi_op} {hi}) {hi_arm}\n    else {last}\n    {dst} = {v};")
    return stmt


def args(rng):
    parts = [clamp(rng) for _ in range(rng.choice([1, 1, 1, 2, 5]))]
    if rng.random() < .25:
        parts.append(rng.choice(["    y = selected;", "    selected = 0;", "    z = proposed + 1;", "    proposed = 2;", "    w->selected = w->selected;"]))
    if rng.random() < .06:
        parts.insert(0, "    volatile int q;")
    if rng.random() < .08:
        parts.append("    " + common.c_text(rng, 4))
    return [func(rng, "\n".join(parts)), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"clamp_chain_expression.variants": args}
