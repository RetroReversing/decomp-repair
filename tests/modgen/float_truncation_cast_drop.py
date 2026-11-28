"""Generators for float_truncation_cast_drop (tests/module_diff.py): `((s32) d)` in float arithmetic and `(d >= 0.0f) && (d < best)` range tests."""
from . import common

CASTS = ["s32", "int", "long", "signed int", "u32", "unsigned", "unsigned  int", "s16", "f32"]


def expr(rng):
    c = rng.choice(CASTS[:6] * 3 + CASTS)
    v = rng.choice(["d", "d", "e", "n"])
    cast = f"(({c}) {v})"
    return rng.choice([f"{cast} < best", f"best > {cast}", f"y - ({cast} * n)", f"x = {cast};", f"g({cast})", f"{cast} + 1", f"2*{cast}", f"x == {cast}", f"a != {cast} ", f"x = ({c}) {v};", f"{cast}"])


def range_test(rng):
    v = rng.choice(["d", "e"])
    k = rng.choice(["0.0f", " 1.5f ", "x", "a + 1", "lo"])
    second = rng.choice([f"({v} < best)", f"(best > {v})", f"(best < {v})", f"({v} <= best)"])
    body = rng.choice(["x = 1;", "{ x = 1; y = 2; }", " ", "g(d);"])
    tail = rng.choice(["", "", "", " else { z = 0; }", "\n    else z = 1;"])
    ws = rng.choice([" ", "\n    ", ""])
    return f"    if (({v} >= {k}) && {second}){ws}{{ {body} }}{tail}"


def cases(rng):
    params = rng.choice(["", "f32 e", "float d, s32 n", "s32 n, f32 e, s32 k"])
    lines = [f"void f({params}) {{", "    f32 d;", rng.choice(["    float e;", "    register f32 e;", "    s32 e;"]), "    s32 n;"]
    for _ in range(rng.randint(1, 5)):
        lines.append(rng.choice([f"    if ({expr(rng)}) {{ h(); }}", f"    {expr(rng)}", range_test(rng), range_test(rng), f"    // {expr(rng)}", common.c_text(rng, 3)]))
    lines.append("}")
    return ["\n".join(lines), "f" if rng.random() < .95 else "z"]


FUNCTIONS = {"float_truncation_cast_drop.variants": cases}
