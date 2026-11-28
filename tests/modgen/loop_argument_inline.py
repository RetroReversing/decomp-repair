"""Generators for loop_argument_inline (tests/module_diff.py): `do { ... } while` loops whose first call takes a local m2c computed
one iteration ahead (`arg = 0 & 0xFF;` above, `arg = ((s32) i) & 0xFF;` last in the body)."""
from . import common
from .wave3_m_common import func

EXPRS = ["((s32) i) & 0xFF", "i & 0xFF", "(i + 1) & 3", "i * 2", "(u8) i", "i << 2", "i ^ 5", "(i >> 1) + 1", "i - 1", "~i & 0xF", "i < 3",
         "(i)", "i ** 2", "5 < i < 9", "0x10 | i", "i & 0xFFu", "-i", "i", "i * (i + 1)"]
PRESETS = ["0", "0 & 0xFF", "1", "3", "(1 + 1) & 3", "0x0", "2", "1 & 255", "0u", "0 ^ 5", "4", "(0 >> 1) + 1", "-1", "16"]


def matching(expr, start):
    """The entry value the Python would accept for `expr` at counter `start` (so the loop is accepted most of the time)."""
    from decomprepair.loop_argument_inline import _value
    try:
        v = _value(expr, "i", int(start, 0))
    except Exception:
        return None
    return None if v is None else str(v)


def loop(rng, arg="arg", i="i"):
    expr = rng.choice(EXPRS)
    pre = rng.choice(PRESETS)
    start = rng.choice(["0"] * 8 + ["1", "2", "0x1"] + ["01"] * (rng.random() < .03))
    pre = matching(expr, start) if rng.random() < .8 else None
    pre = pre or rng.choice(PRESETS) + (" " * (rng.random() < .01) + "00" * (rng.random() < .01))
    step = rng.choice([f"{i}++;", f"{i} += 1;", f"{i} += 2;", f"{i}++ ;"])
    first = rng.choice([f"call({arg}, 1);", f"call({arg}, {arg});", "call(2);", f"x = {arg} + 1;"])
    after = rng.choice(["", f"y = {arg};", f"call2({arg});"])
    last = f"{arg} = {expr.replace('i', i)};" if rng.random() < .95 else f"{arg} == 2;"
    wrap = rng.random() < .25
    setup = f"{arg} = {pre};"
    if wrap:
        setup = f"do {{ {setup} }} while (0);"
    decl = rng.choice([f"    s32 {arg};\n", f"    int {arg};\n", ""])
    return (f"{decl}    {i} = {start};\n    {setup}\n    do {{\n        {first}\n        {step}\n        {after}\n        {last}\n    }} while ({i} < 8);")


def args(rng):
    parts = [loop(rng) for _ in range(rng.choice([1, 1, 2]))]
    if rng.random() < .1:
        parts.append(f"    q = arg;")
    if rng.random() < .08:
        parts.append("    " + common.c_text(rng, 4))
    return [func(rng, "\n".join(parts)), "func_80001234" if rng.random() < .95 else "missing"]


FUNCTIONS = {"loop_argument_inline.variants": args}
