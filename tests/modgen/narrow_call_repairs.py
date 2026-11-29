"""Generators for narrow_call_repairs.variants: a call whose prototype takes a narrow formal, an argument that is a 32-bit local, and a dead
word local declared before it (the donor)."""
from modgen.wave21a_common import ARCHES, block, call_stmt, finish, header, pick_name, simple


def src(rng):
    names = ["a", "b", "d", "e", "r"]
    types = {n: rng.choice(["s32", "s32", "u32", "int", "u16", "u8", "s16"] if rng.random() < .15 else ["s32", "s32", "u32", "int"]) for n in names}
    decl = "".join(f"  {types[n]} {n};\n" for n in names)
    body = []
    for _ in range(rng.randint(1, 3)):
        body.append(simple(rng, ["d", "e"] if rng.random() < .6 else names))
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        callee = rng.choice(["show(a, 1);", "put(a);", "show(b, d);", "r = get(a);", "put(b);", "r = pick(a, e);", "show(a, a);", "note(a);",
                             "if (x) { put(a); }", "if (x) {\n put(a);\n } else {\n put(b);\n }", "show(a + 1, 2);", "put(a)", "take(a);", "tick(a, 2);"])
        body.append(callee)
        if rng.random() < .5:
            body.append(simple(rng, names))
    if rng.random() < .3:
        body.append(block(rng, names, 1, lo=1, hi=2))
    params = rng.choice(["s32 x", "s32 x, s32 y", "void", "s32 x, s32 *p"])
    text = f"void h({params}) {{\n{decl}" + "\n".join(body) + "\n}\n"
    if rng.random() < .05:
        text = text.replace("{\n", "{\n  volatile s32 q;\n", 1)
    return finish(rng, text)


def args(rng):
    return [src(rng), pick_name(rng), header(rng, always=("show", "put", "get", "pick")), rng.choice(ARCHES)]


FUNCTIONS = {"narrow_call_repairs.variants": args}
