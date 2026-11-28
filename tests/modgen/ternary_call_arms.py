"""Generators for ternary_call_arms (tests/module_diff.py): calls with a `?:` argument, followed by a movable statement or not."""
from .wave3_m_common import func

CONDS = ["(op[1] & 0xC0)", "a", "x == 1", "(a)", "((b))", "f(x)", "a = 1", "a++", "a != b", "(a < b) && c", "x ? y : z"]
ARMS = ["1", "0", "x", "(y)", "a ? b : c", "g(2)", "-1"]


def _arg(rng):
    return rng.choice(["gfx", "a", "3", "(s32) b", "buf[1]", "h(x, y)"])


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        c = rng.choice(CONDS)
        tern = rng.choice([f"{c} ? {rng.choice(ARMS)} : {rng.choice(ARMS)}", f"({c} ? {rng.choice(ARMS)} : {rng.choice(ARMS)})"])
        args = [_arg(rng) for _ in range(rng.randint(0, 2))]
        args.insert(rng.randint(0, len(args)), tern)
        if rng.random() < .1:
            args.append("p ? 1 : 2")
        res = rng.choice(["", "", "gfx = ", "x = "])
        fn = rng.choice(["func_800434B0", "foo", "if", "return", "bar"])
        pre = rng.choice(["    ", "    ", "\t", "    if (q)\n        "])
        lines.append(f"{pre}{res}{fn}({', '.join(args)});")
        if rng.random() < .6:
            lines.append(rng.choice(["    n = 5;", "    cmd += 2;", "    op = cmd;", "    i++;", "    gfx = 2;", "    y(1);", "    x = x + 1;", "    k = z;"]))
    body = "\n".join(lines)
    name = "func_80001234" if rng.random() < .95 else "missing"
    return [func(rng, body), name]


FUNCTIONS = {"ternary_call_arms.variants": variants, "ternary_call_arms.rewrites": variants}
