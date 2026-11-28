"""Generators for call_pair_address_share (tests/module_diff.py)."""
import random

from . import common


def variants(rng):
    names = ["edgeA", "edgeB", "pt", "v"]
    lines = ["extern void closest(f32 *, f32 *, f32 *, f32 *);"]
    if rng.random() < .4:
        lines.append("#define edgeB edges[0]")
    decls = []
    for n in rng.sample(names, rng.randint(1, 3)):
        decls.append(rng.choice([f"f32 {n}[3];", f"s32 {n};", f"volatile u8 {n}[2];", f"struct Foo {n};", f"return {n};", f"f32 *{n};", f"f32 {n}[3]  ;"]))
    if rng.random() < .5:
        decls.append("f32 edges[4];")
    body = list(decls)
    for _ in range(rng.randint(1, 4)):
        n = rng.choice(names)
        a = rng.choice([f"closest(&{n}, a, b, p);", f"closest( & {n}, a);", f"closest(&{n}[1], a);", f"closest(&{n}.x, a);", f"closest(p, &{n});"])
        b = rng.choice([f"da = dist2(&{n}, p);", f"db = dist2(&{n}, p);", f"closest(&{n}, b);", f"x = dist2(&{rng.choice(names)}, g(p));", "x = 1;", f"if (c) dist2(&{n}, p);", f"dist2(&{n}->f, 1);"])
        body.append(a)
        if rng.random() < .85:
            body.append(b)
        if rng.random() < .1:
            body.append(rng.choice(["{", "}", "for (i = 0; i < 2; i++) {"]))
    if rng.random() < .05:
        body.append("__repair_point = 0;")
    if rng.random() < .1:
        body.append(common.c_text(rng, 2))
    head = rng.choice(["f32 f(f32 *a, f32 *b, f32 *c, f32 *p) {", "void f(void)\n{"])
    sep = rng.choice(["\n    ", "\n    ", " "])
    src = "\n".join(lines) + "\n" + head + sep + sep.join(body) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "g"]


FUNCTIONS = {"call_pair_address_share.variants": variants}
