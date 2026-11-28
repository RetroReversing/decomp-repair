"""Generators for value_repairs (tests/module_diff.py): integer formals with mask/store evidence, a pointer local read
only as `(s32)` bits, and `x = a + b;` sums into integer or pointer locals."""
from . import common

PTYPES = ["s32", "u32", "int", "unsigned int", "s16", "f32"]


def params(rng):
    names = ["arg0", "arg1", "n", "count"]
    ps = [f"{rng.choice(PTYPES[:4] * 3 + PTYPES)} {names[i]}" for i in range(rng.randint(0, 3))]
    return ", ".join(ps) or "void", [p.split()[-1] for p in ps]


def stmt(rng, ps):
    p = rng.choice(ps) if ps else "x"
    return rng.choice([
        f"y = {p} & 0xFF;", f"y = {p} & 0xffff;", f"y = ({p} & 0xFFFF) + 1;", f"*(u8 *)q = {p};", f"*(s16 *)(q + 4) = {p};",
        f"*(u32 *)q = {p};", f"y = {p} + 3;", f"y = {p};", f"y = {p} & 0xFFF;",
    ])


def lifetime(rng):
    ptr = rng.choice(["p", "ptr"])
    decl = [f"    s32 *{ptr};"] + [f"    s32 {s};" for s in rng.sample(["t", "u", "v"], rng.randint(0, 3))]
    body = [f"    {ptr} = (s32 *){rng.choice(['arr[0]', 'arr [ 12 ]', 'tab[3]', 'f(1)'])};"]
    for _ in range(rng.randint(0, 3)):
        body.append(rng.choice([f"    y = (s32) {ptr};", f"    g((s32){ptr}, 1);", f"    y = (s32)  {ptr} + 2;"] * 3 + [f"    y = {ptr}[0];", f"    z = {ptr};"]))
    if rng.random() < .3:
        body.insert(0, "    t = 5;")
    return decl, body


def sums(rng):
    out_d, out_b = [], []
    for v in rng.sample(["a", "b", "c"], rng.randint(1, 2)):
        kind = rng.choice(["s32 {v};", "u32 {v};", "int {v};", "unsigned int {v};", "void *{v};", "char *{v};", "u8 *{v};", "s16 *{v};", "f32 {v};"])
        out_d.append("    " + kind.format(v=v))
        left = rng.choice(["x", "arg0", "(i * 4)", "arr[i]", "(a + b)", "foo(1)", "(s32) k"])
        right = rng.choice(["y", "0x10", "(j << 2)", "*(s32 *)(q)", "a", v, "m[1]"])
        op = rng.choice(["+"] * 6 + ["-", "+="])
        out_b.append(f"    {v} = {left} {op} {right};")
    if rng.random() < .5:
        out_b.append(rng.choice(["    f(i + *(s32 *)(q + 4));", "    f(i + *(u32 *)(arg0 + 8) , 2);", "    g(k + * (int *)(p + (n - 1)));",
                                 "    h(k + *(s32 *)(p = 3));", "    h(k + *(s32 *)(foo(2)));"]))
    return out_d, out_b


def source(rng):
    sig, ps = params(rng)
    decls, body = [], []
    for _ in range(rng.randint(0, 3)):
        body.append("    " + stmt(rng, ps))
    r = rng.random()
    if r < .35:
        d, b = lifetime(rng)
        decls += d
        body += b
    elif r < .85:
        d, b = sums(rng)
        decls += d
        body += b
    if rng.random() < .05:
        body.append("    volatile int w;" if rng.random() < .5 else "#define Q 1")
    if rng.random() < .1:
        body.append("    " + common.c_text(rng, 4))
    decls.append("    int y;")
    rng.shuffle(body) if rng.random() < .15 else None
    return f"{rng.choice(['void', 's32'])} f({sig}) {{\n" + "\n".join(decls + body) + "\n}\n"


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"value_repairs.variants": variants}
