"""Generators for field_order_repairs: `typedef struct { ... } Rec;` records (header or source; plain, array, pointer and rejected fields) with
functions that store into fields in adjacent statements (`r->a = x; r->b = 1;`) or chain-assign two fields (`r->a = r->b = v;`),
and the shapes that refuse (address taken, macros, calls and side effects in the value, different field types, shadowed records)."""
from . import common

FTYPES = ["s32"] * 6 + ["s32", "u8", "u16", "int", "f32", "unsigned int", "char", "u32 *", "struct Foo *", "s64"]


def record(rng):
    names = rng.sample(["a", "b", "c", "d", "len", "pos"], rng.randint(2, 5))
    lines = []
    for n in names:
        t = rng.choice(FTYPES)
        r = rng.random()
        if r < .08:
            lines.append(f"{t.rstrip(' *')} {n}[{rng.choice(['4', '0x10', '0', '00'])}];")
        elif r < .1:
            lines.append(f"volatile {t} {n};")
        elif r < .12:
            lines.append(f"{t} {n} : 3;")
        else:
            lines.append(f"{t}{'' if t.endswith('*') else ' '}{n};")
    if rng.random() < .05:
        lines.append(rng.choice(["union { int q; } u;", "#define Q 1"]))
    tag = rng.choice(["", "", " Tag"])
    text = f"typedef struct{tag} {{ " + " ".join(lines) + f" }} Rec;\n"
    return text, names


def source(rng, names):
    var = rng.choice(["r", "r", "rec", "p"])
    ptr = rng.random() < .75
    acc = "->" if ptr else "."
    if rng.random() < .05:
        acc = "." if ptr else "->"
    sig = f"Rec *{var}" if ptr else f"Rec {var}"
    if rng.random() < .1:
        sig = "Rec *r, Rec *q"
    scal = ["x", "y"]
    lines = [f"void f({sig}, s32 x, s32 *y) {{", "    s32 i;"]
    if rng.random() < .1:
        lines.append(f"    Rec {var};")
    for _ in range(rng.randint(1, 3)):
        kind = rng.choice(["pair", "pair", "chain", "chain", "mixed"])
        a, b = rng.choice(names), rng.choice(names)
        if rng.random() < .85 and len(names) > 1:
            b = rng.choice([n for n in names if n != a])
        if kind == "chain":
            rhs = rng.choice(["x", "x + 1", "0", "x * 2", "-1", "x", "x + 1", "foo(x)", "x = 1", "i, 2", "*y", "x ? 1 : 2"])
            lines.append(f"    {var}{acc}{a} = {var}{acc}{b} = {rhs};")
        else:
            idx = rng.choice(["", "", "[0]", "[i]", "[ 1 ]", "[x]", "[z]"])
            ra = rng.choice(["x", "1", "-2", "0x10", "i", "y", "foo", "010", "5u"])
            rb = rng.choice(["x", "1", "-2", "i", "z", "7"])
            lines.append(f"    {var}{acc}{a}{idx} = {ra};")
            lines.append(f"    {var}{acc}{b if kind == 'pair' else a}{idx if rng.random() < .8 else ''} = {rb};")
        if rng.random() < .3:
            lines.append("    " + rng.choice(["use(i);", "i++;", "foo();", "{", "}", ";"]))
    if rng.random() < .08:
        lines.append(f"    use(&{var});")
    if rng.random() < .05:
        lines.append("    " + common.c_text(rng, 3).replace("\n", " "))
    lines.append("}")
    return "\n".join(lines) + "\n"


def args(rng):
    rec, names = record(rng)
    src = source(rng, names)
    hdr = rng.choice(["", "#define Q 1\n", "#define a 0\n", "#define len 4\n"]) if rng.random() < .15 else ""
    if rng.random() < .7:
        header = rec + hdr
    else:
        header, src = hdr, rec + src
    return [src, rng.choice(["f"] * 14 + ["g"]), header]


FUNCTIONS = {"field_order_repairs.variants": args}
