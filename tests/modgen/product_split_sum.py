"""Generators for product_split_sum (tests/module_diff.py): `e * N` and `N * e` in statements, calls and conditions."""
from . import common

OPS = ["x", "a->b", "arr[i]", "p->q->r", "((a - 0x12) / 10)", "(u32) y", "(s16) z", "foo(x)", "f", "v", "(x + 1)", "*p", "&q", "s->arr[2].f", "x++", "g.h", "(x)", "vol", "x << 2"]
NUMS = ["3", "13", "0xD", "0x10", "2", "64", "65", "1", "0", "7u", "5.0", "100", "0X1F", "2f", "8"]


def stmt(rng):
    e, n = rng.choice(OPS), rng.choice(NUMS)
    prod = rng.choice([f"{e} * {n}", f"{n} * {e}", f"{e}*{n}", f"{n}*{e}"])
    tail = rng.choice(["", "", " + 0x12", " - k", " * 2", " / 3", " >> 2", " + w * 3"])
    pre = rng.choice(["", "", "", "k + ", "k - ", "-", "- ", "k * ", "k / ", "&", "k & "])
    return rng.choice([f"t = {pre}{prod}{tail};", f"t = ({prod}){tail};", f"foo({pre}{prod}, 1);", f"if ({prod} > 4) {{ t = 1; }}",
                       f"t = arr[{prod}];", f"return {prod};", f"t = ({pre}{prod});", f"foo(a, {prod});", f"t = {pre}{prod}{tail};",
                       f"t = (u8) {prod};", f"t += {prod};", f"t *= 3;", f"t = a ** {n};"])


def source(rng):
    ind = "  "
    out = ["s32 f(s32 a) {"]
    if rng.random() < .3:
        out.append(ind + rng.choice(["f32 f;", "float v;", "volatile s32 vol;", "s32 k, w;", "f64 *x;", "volatile u8 *p;"]))
    for _ in range(rng.randint(1, 4)):
        out.append(ind + stmt(rng))
        if rng.random() < .1:
            out.append(ind + common.c_text(rng, 4))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    args = [source(rng), rng.choice(["f"] * 19 + ["g"])]
    r = rng.random()
    if r < .15:
        args.append(rng.choice(["float g1;", "volatile s32 x;", "", "u32 k;"]))
    elif r < .3:
        args.append(None)
    return args


FUNCTIONS = {"product_split_sum.variants": variants}
