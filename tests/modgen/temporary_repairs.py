"""Generators for temporary_repairs (tests/module_diff.py): a store followed by a call taking a casted float multiply,
integer parameters assigned a product through an existing local, and pointer loads through a spare void-pointer local."""
from . import common

ITYPES = ["s32", "u32", "int", "unsigned int", "s16"]
PT = ["void", "char", "s8", "u16", "s32"]


def head(rng):
    ps = []
    for n in rng.sample(["a", "b", "n"], rng.randint(0, 3)):
        ps.append(f"{rng.choice(ITYPES)} {n}")
    return ", ".join(ps) or "void", [p.split()[-1] for p in ps]


def float_store(rng, names):
    t = rng.choice(["f64", "double", "f32", "float"])
    store = rng.choice(["p->x = 1;", "*q = v;", "x = 2;", "y += 1;", "a[0] = b[1];", "x = g(1);", "z == 3;", "x = y;", "n = 4;"])
    call = rng.choice(["f", "f", "foo", "if", "return", "while"])
    return [f"    {store}", f"    {call}(({t}) {rng.choice(['a', 'x', 'b'])} * {rng.choice(['b', 'y', 'k'])}, 1);"]


def split_mul(rng, names):
    lhs = rng.choice(names or ["a"])
    local = rng.choice(["t", "u"])
    out = [f"    {lhs} = {rng.choice(['a * b', 'b * 4', 'n * 3 * a', 'k * 2', 'foo(1) * 2', 'a * b++'])};"]
    if rng.random() < .5:
        out.append(rng.choice([f"    y = {local};", f"    {local} = 3;", f"    {local} == 1;", f"    {local} += 1;", ""]))
    return out, local


def pointer(rng):
    lhs = rng.choice(["p", "q"])
    ty = rng.choice(PT)
    spare = rng.choice(["v", "w"])
    out = [f"    {rng.choice(['', 'if (c) '])}{lhs} = *{rng.choice(['(void ***)a', '(char **)(b + 4)', '(s32 *)r', '(void **) z', 'foo(1)', '(u8 **)q++'])};"]
    if rng.random() < .6:
        out.append(rng.choice([f"    {spare} = {lhs};", f"    {spare} = {spare} + 1;", f"    g({spare});", f"    {spare} = {spare};", f"    y = {spare};"]))
    return out, [f"{ty} *{lhs};", f"void *{spare};"]


def source(rng):
    sig, names = head(rng)
    decls, body = [], []
    r = rng.random()
    if r < .4:
        body += float_store(rng, names)
        if rng.random() < .5:
            decls.append(rng.choice(["s32 x;", "int y;", "f64 d;", "x;"]))
    if rng.random() < .5:
        b, local = split_mul(rng, names)
        body += b
        ty = rng.choice(ITYPES)
        decls += [f"{ty} {local};"] * rng.choice([0, 1, 1, 1, 2])
    if rng.random() < .4:
        b, d = pointer(rng)
        decls += d
        body = b + body if rng.random() < .3 else body + b
    if rng.random() < .1:
        decls.append(rng.choice(["volatile int w;", "#define Q 1"]))
    if rng.random() < .1:
        body.append("    " + common.c_text(rng, 4))
    if rng.random() < .1:
        body.append("    __repair_value = 1;")
    return f"{rng.choice(['void', 's32'])} f({sig}) {{\n" + "\n".join("    " + d for d in decls) + "\n" + "\n".join(body) + "\n}\n"


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"temporary_repairs.variants": variants}
