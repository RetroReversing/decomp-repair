"""Generators for float_sum_store_fence (tests/module_diff.py): the test's sum around stores, with random runs."""
from . import common


def store(rng, v):
    return rng.choice(["box[%d] = a;" % rng.randint(0, 5), "box[%d] = b + 1;" % rng.randint(0, 5), "*(f32 *)p = c;", "{ }", "{ } ", "out[1] = a * b;",
                       f"g({v});", f"box[2] = {v};", "if (a) { b = 1; }", "x = y;", "a", "return;", "box[1]=a;", "*(f32 *)(q + 4) = e;", "goto l;", "(*p) = 3;", "foo(1);", "t = (int)a;"]
                      if rng.random() < .2 else
                      ["box[1] = a;", "box[3] = b;", "box[5] = c;", "{ }", "*(f32 *)p = c;", "out[1] = a * b;", "(*p) = 3;"])


def variants(rng):
    v = rng.choice(["length2", "len"])
    a, b = rng.choice([("y2", "x2"), ("x2", "y2"), ("x2", "x2")])
    first = f"{v} = {a} + {b};" if rng.random() < .95 else f"{v} = {a} - {b};"
    run = [store(rng, v) for _ in range(rng.choice([0, 1, 2, 2, 3, 3, 4, 9]))]
    second = rng.choice([f"{v} += z2;"] * 6 + [f"{v} = {v} + z2;", f"{v} -= z2;", f"{v} += 1;", f"{v}   +=  z2 ;"])
    after = [store(rng, v) for _ in range(rng.randint(0, 2))]
    lines = [f"f32 x2, y2, z2, {v};", "x2 = a * a;", "y2 = b * b;", "z2 = c * c;", first] + run + [second] + after + [f"out[3] = {v} * 0.5f;"]
    if rng.random() < .1:
        lines.insert(rng.randint(1, len(lines)), rng.choice(["volatile int q;", "goto done;", "asm(\"nop\");"]))
    if rng.random() < .1:
        lines.insert(len(lines) - 1, first)
    body = "\n    ".join(lines)
    src = f"void f(f32 *out, f32 *box, f32 a, f32 b, f32 c) {{\n    {body}\n}}\n"
    if rng.random() < .05:
        src += "\n" + common.c_text(rng, 4)
    return [src, rng.choice(["f"] * 9 + ["h"])]


FUNCTIONS = {"float_sum_store_fence.variants": variants}
