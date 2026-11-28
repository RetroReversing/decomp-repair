"""Generators for quotient_chain_stage (tests/module_diff.py): `x = (((a * n) / 1000) >> 6) / 3;` on unsigned operands."""
from . import common

DIVS = [1000, 1000, 3, 5, 10, 7, 100, 1, 60, 0]
SHIFTS = [6, 6, 7, 8, 16, 1, 31, 0, 12]
DIVIDENDS = ["a * n", "(u32) a * n", "x * 100", "(unsigned int) v * 7", "a * 10u", "cnt * k", "((a * b))", "sizeof(x) * n", "a / 2", "p->len * n"]


def source(rng):
    ind = "  "
    out = ["void f(u32 a, s32 n) {"]
    for decl in rng.sample(["u32 x;", "u32 cnt, k;", "s32 v;", "unsigned int b;", "u16 w;", "u32 *p;", "u32 *q, r;"], rng.randint(0, 4)):
        out.append(ind + decl)
    for _ in range(rng.randint(1, 3)):
        d = rng.choice(DIVIDENDS)
        first = rng.choice(DIVS)
        sh = rng.choice(SHIFTS)
        second = rng.choice(DIVS[:6] + [rng.randint(0, 3000)])
        suf = rng.choice(["", "", "", "u", "U"])
        inner = f"(({d}) / {first}{rng.choice(['', 'u'])})" if rng.random() < .8 else f"({d} / {first})"
        if rng.random() < .15:
            inner = f"(({inner}))"
        expr = f"({inner} >> {sh}) / {second}{suf}"
        lhs = rng.choice(["x", "p->y", "v", "arr[2]", "x"])
        stmt = rng.choice([f"{lhs} = {expr};", f"{lhs} = ({expr});", f"{lhs} = ((({expr})));", f"if ({expr}) {{ y = 1; }}",
                           f"foo({expr});", f"{lhs} = {expr} + 1;", f"{lhs} = a + {expr};"] + [f"{lhs} = {expr};"] * 4)
        out.append(ind + stmt)
        if rng.random() < .2:
            out.append(ind + common.c_text(rng, 4))
        if rng.random() < .1:
            out.append(ind + rng.choice(["__repair_quotient = 0;", "__repair_quotient_ = 1;"]))
    out.append("}")
    return "\n".join(out)


def asm(rng):
    return rng.choice(["", "", "lui $a0, 0x10624DD3\nori 0xAAAAAAAB", "li 0xCCCCCCCD", "0x10624dd3 0xaaaaaaab", "nop"])


def variants(rng):
    args = [source(rng), rng.choice(["f"] * 19 + ["g"])]
    if rng.random() < .5:
        args.append(asm(rng))
    return args


FUNCTIONS = {"quotient_chain_stage.variants": variants}
