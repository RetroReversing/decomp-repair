"""Generators for assign_after_use_swap: a use of a pointer local, then the line assigning it."""
from . import common

USES0 = ["(*(u16 *)((char *)(p) + 0x1BC)) += table[idx * 2];", "*(u16 *)((char *)(p) + 8) += tbl[i];", "*(s16 *)p = 3;",
        "p->x = 1;", "g(p);", "*p += i++;", "x = p[1];", "p = p + 1;", "*(u16 *)(p + q) += tbl[idx * 2];"]
USES = USES0[:3] * 4 + USES0
ASSIGN0 = ["p = obj + (idx * 2);", "p = base + i * 2;", "p = p + 1;", "p = f(i);", "p == 3;", "p = obj;", "p = q++;", "p = &arr[i];"]
ASSIGN = ASSIGN0[:3] * 4 + ASSIGN0


def variants(rng):
    local = rng.choice(["p", "p", "p", "q"])
    decls = ["    u16 idx;", f"    void *{local};" if rng.random() < .95 else "    int z;", "    char *q;"]
    body = ["    idx = rec[20];"] if rng.random() < .5 else []
    if rng.random() < .15:
        body.append("    p = 0;")
    body.append("    " + rng.choice(USES))
    body.append("    " + rng.choice(ASSIGN).replace("p", local, 1))
    if rng.random() < .5:
        body.append("    done();")
    src = "void f(u16 *rec, char *obj)\n{\n" + "\n".join(decls[:rng.randint(1, 3)]) + "\n\n" + "\n".join(body) + "\n}\n"
    if rng.random() < .1:
        src += common.c_text(rng, 4)
    hdr = rng.choice(["", "extern s16 table[];", "extern s16 tbl[];"])
    return [src, rng.choice(["f"] * 10 + ["g"]), hdr]


FUNCTIONS = {"assign_after_use_swap.variants": variants}
