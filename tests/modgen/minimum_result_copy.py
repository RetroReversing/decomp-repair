"""Generators for minimum_result_copy (tests/module_diff.py): a call result later overwritten inside braces, ending in `if (v < K)`."""
from . import common

VARS = ["d0", "dist", "best", "t"]
TYPES = ["f32", "float", "s32", "int", "register f32", "double", "u32"]
CALLS = ["dist(a, p)", "func_80001000(b)", "sqrtf(x)", "g()"]


def source(rng):
    ind = rng.choice(["    ", "\t"])
    vs = rng.sample(VARS, rng.randint(1, 2))
    out = ["void f(s32 a) {"]
    for v in vs:
        if rng.random() < .93:
            out.append(f"{ind}{rng.choice(TYPES)} {v};")
    for v in vs:
        out.append(f"{ind}{v} = {rng.choice(CALLS)};")
        for _ in range(rng.randint(0, 3)):
            out.append(ind + rng.choice(["d1 = dist(b, p);", "d2 = dist(c, p);", "q = *r;", "foo(a);", "x = y;", "z = " + v + ";", "p->x = 1;"]))
        for _ in range(rng.randint(1, 3)):
            kind = rng.random()
            if kind < .6:
                out.append(f"{ind}if (d1 < d2) {{")
                out.append(f"{ind}{ind}{v} = d1;")
                if rng.random() < .3:
                    out.append(f"{ind}}} else if (d2 < {v}) {{")
                    out.append(f"{ind}{ind}{v} = d2;")
                out.append(f"{ind}}}")
            elif kind < .75:
                out.append(f"{ind}{v} = d1;")
            else:
                out.append(f"{ind}if (a) {{ bar(); }}")
        out.append(f"{ind}if ({v} < {rng.choice(['LIMIT', '4.0f', '1'])}) {{ baz(); }}" if rng.random() < .93 else f"{ind}if ({v} > 1) {{}}")
    if rng.random() < .2:
        out.append(common.c_text(rng, 3))
    out.append("}")
    return "\n".join(out)


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"minimum_result_copy.variants": variants}
