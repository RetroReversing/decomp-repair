"""Generators for sibling_return_store: a cache lookup that marks one block (`fresh->state = 2;`) and returns another (`return hit;`)."""
from .wave3_m_common import func

TYPES = ["Block", "struct Node", "Entry", "const Block", "static Block"]
FIELDS = ["state", "flags", "pos.x", "kind"]
VALUES = ["2", "0", "-1", "NULL", "0x10", "- 3", "x", "1"]


def variants(rng):
    t = rng.choice(TYPES)
    other = rng.choice(["Other", t, t, t])
    params = f"{t} *fresh, {other} *hit" if rng.random() < .8 else f"{t} *fresh"
    fld = rng.choice(FIELDS)
    val = rng.choice(VALUES)
    stmts = []
    if rng.random() < .8:
        stmts.append(f"    fresh->{fld} = {val};")
    if rng.random() < .3:
        stmts.append(f"    fresh->{rng.choice(FIELDS)} = {rng.choice(VALUES)};")
    form = rng.randrange(5)
    if form == 0:
        stmts.append("    if (fresh->kind == 0) {\n        return fresh;\n    }")
        stmts.append(f"    hit->{fld} = {val};" if rng.random() < .2 else "    foo(hit);")
        stmts.append("    return hit;")
    elif form == 1:
        stmts.append("    if (x) return hit;")
        stmts.append("    return fresh;")
    elif form == 2:
        stmts.append("    if (x)\n        return hit;\n    else\n        return fresh;")
    elif form == 3:
        stmts.append(f"    if (x) {{\n        hit->{fld} = {val};\n        return hit;\n    }}\n    return fresh;")
    else:
        stmts.append("    {\n        return hit;\n    }")
    if rng.random() < .15:
        stmts.insert(0, rng.choice(["    int *p, *q;", "    void *v = 0;", "    Block *a = fresh, *b;"]))
    body = "\n".join(stmts)
    name = "func_80001234" if rng.random() < .97 else "nothere"
    src = func(rng, body)
    src = src.replace("(void)", f"({params})").replace("(s32 arg0)", f"({params})").replace("(s32 arg0, s32 arg1)", f"({params})")
    return [src, name]


FUNCTIONS = {"sibling_return_store.variants": variants}
