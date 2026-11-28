"""Generators for float_difference_locals: cross products of integer differences converted to float."""

def diff(rng, a, b):
    return rng.choice([f"(f32) ({a} - {b})", f"(float)({a} - {b})", f"(f32) ({a}-{b})", f"(f32) (p->{a} - p->{b})", f"(f32) (v[{rng.randint(0, 3)}] - {b})"])


def stmt(rng):
    pts = [("x1", "x0"), ("x2", "x0"), ("y1", "y0"), ("y2", "y0")]
    rng.shuffle(pts)
    d = [diff(rng, *p) for p in pts]
    if rng.random() < .1:
        d[0] = rng.choice(["(f32) (a)", "(f32) x", "(f32) (a + b)", "(f32) (-a)", "(f32) (a->b)", "(f32) foo(a - b)"])
    if rng.random() < .1:
        d = d[:rng.randint(1, 2)] + d[:1]
    e = f"({d[0]} * {d[-1]}) - ({d[1 % len(d)]} * {d[2 % len(d)]})"
    kind = rng.random()
    if kind < .45:
        return f"    if (({e}) < 0.0f) {{\n        go();\n    }}"
    if kind < .75:
        return f"    r = {e};"
    if kind < .85:
        return f"    r = {e} + g(1);"
    if kind < .92:
        return f"    r = ok ? {e} : 0.0f;"
    return f"    r = q = {e};"


def args(rng):
    body = "\n".join(stmt(rng) for _ in range(rng.randint(1, 3)))
    decls = "    f32 r;\n"
    src = f"s32 f(s32 x0, s32 y0) {{\n{decls}{body}\n    return 0;\n}}\n"
    if rng.random() < .03:
        src = src.replace("r;", "repair_diff;", 1)
    return [src, rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"float_difference_locals.variants": args}
