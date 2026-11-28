"""Generators for pointer_sum_cse_barrier: `P = (T *)(A + B);`, reads through P, then a later `A + (B + K)` or `A + B + K`."""
from .wave3_m_common import func

USES = ["foo(x, {a} + ({b} + {k}));", "foo((u32){a} + (u32)({b} + {k}), 1);", "y = ({b} + {k}) + {a};", "y = {a} + {b} + {k};", "y = {b} + {a} + {k};",
        "foo((u32 *){a} + (int)({b} + {k}));", "y = {a} + {b};", "y = {a} + ({b} + {k}) + P->z;", "bar({a} + ({b} + 0x9C));"]
DEFS = ["P = (R *)({a} + {b});", "P = {a} + {b};", "P = ({a} + {b});", "P = (unsigned int)({a} + {b});", "P = {b} + {a};", "{a} = {a} + {b};"]


def variants(rng):
    a, b = rng.choice([("records", "temp_s1"), ("base", "off"), ("a", "b")])
    k = rng.choice(["4", "0x9C", "12"])
    fmt = lambda t: t.format(a=a, b=b, k=k)  # noqa: E731
    stmts = [fmt(rng.choice(DEFS))]
    stmts += ["x = P->w;"] * rng.choice([0, 1, 1, 2])
    mid = fmt(rng.choice(USES))
    if rng.random() < .2:
        mid = mid.replace("foo", "P = 0; foo", 1) if "foo" in mid else mid
    if rng.random() < .2:
        stmts.append("if (P->parent == 0xFF) {\n        " + mid + "\n    }")
    elif rng.random() < .15:
        stmts.append("if (n) bar(); else " + mid)
    else:
        stmts.append(mid)
    if rng.random() < .2:
        stmts.append("P->q = 1;")
    body = "    R *P;\n    " + "\n    ".join(stmts).replace("P", "p" if rng.random() < .0 else "P")
    if rng.random() < .1:
        body = body.replace("P", "records", 1)
    return [func(rng, body), "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"pointer_sum_cse_barrier.variants": variants}
