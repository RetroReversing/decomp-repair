"""Generators for call_result_repairs (tests/module_diff.py): two narrow locals assigned from calls, then compared."""
import random

from . import common

OPS = [">", "<", "==", "!=", ">=", "<="]


def operand(rng, local, ty):
    r = rng.random()
    if r < .7:
        return local
    mask = {"u8": ["0xFF"] * 6 + ["255", "0x00ff", "0xFFF"], "u16": ["0xFFFF"] * 6 + ["65535", "0x0FFFF", "0xFF"]}.get(ty, ["0xFF"])
    return f"({local} & {rng.choice(mask)})"


def call(rng):
    return f"{rng.choice(['get', 'func_80001000', 'rd'])}({rng.choice(['p', '*q', ' * r', 'x', '1', 'a, b', 'p', 'q', 'x'])})"


def body(rng, ty, left, right):
    out = []
    for _ in range(rng.choice([1, 1, 1, 2, 2, 3, 5])):
        if rng.random() < .97:
            stmt = f"{left} = {call(rng)};\n    {right} = {call(rng)};\n    if ({operand(rng, left, ty)} {rng.choice(OPS)} {operand(rng, right, ty)}) {{ y = 1; }}"
        else:
            stmt = rng.choice([f"{left} = 3;", f"x = {left};", common.c_text(rng, 3), f"{right}++;"])
        out.append("    " + stmt)
    return "\n".join(out)


def source(rng):
    ty = rng.choice(["u8"] * 5 + ["u16"] * 5 + ["s8"])
    left, right = rng.sample(["a", "b", "c", "lo", "hi"], 2)
    decls = [f"    {rng.choice(['', 'register '])}{ty} {left}, {right};"]
    if rng.random() < .2:
        decls.append(f"    {ty} {rng.choice(['m', 'n'])}, {rng.choice(['q2', 'k'])};")
    if rng.random() < .1:
        decls.append("    volatile int v;" if rng.random() < .5 else "#define Z 1")
    text = "void f(void) {\n" + "\n".join(decls) + "\n" + body(rng, ty, left, right) + "\n}\n"
    return text


def variants(rng):
    return [source(rng), rng.choice(["f"] * 19 + ["h"])]


FUNCTIONS = {"call_result_repairs.variants": variants}
