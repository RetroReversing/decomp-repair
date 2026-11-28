"""Generators for goto_or_loop (tests/module_diff.py): m2c's labelled `if` that jumps from one arm into the other, the
`while (a || b)` shape of the module docstring, with each condition a spoiler could break."""
import random


def args(rng):
    x, y = rng.choice([("x", "y"), ("a", "b")])
    loop = rng.choice(["loop", "loop", "top"])
    step = rng.choice(["step", "step", "next"])
    ops = ["<=", ">", "<", ">=", "==", "!="]
    c1 = rng.choice([f"{x} {rng.choice(ops)} 0x10000", f"{x} <= 0x10000", f"{x} <= 0x10000", f"({x} <= 0x10000) && {y}", f"{x} <= -1", f"{x}"])
    c2 = rng.choice([f"{y} > 0x10000", f"{y} > 0x10000", f"{y} > 1", f"{y} & 1", f"{y}"])
    first = f"{x} >>= 1;"
    copy = first if rng.random() < .9 else f"{x} >>= 2;"
    jump = rng.choice([f"goto {step};"] * 9 + [f"goto {loop};", f"goto other;"])
    ret = rng.choice(["return f(x, y);", "return f(x, y);", "break;", "if (z) { return 0; }\n            return 1;", "end: return 2;"])
    other_goto = rng.choice([f"goto {loop};"] * 9 + [f"goto {step};"])
    tail_stmt = rng.choice([f"{y} >>= 1;", f"{y} >>= 1;", f"{y} >>= 1;\n            {x} += 1;", f"case 1: {y} = 0;", f"{y} >>= 1; z: {y} = 1;"])
    ind = rng.choice(["    ", "  ", "\t"])
    src = (f"int func_80001(int {x}, int {y}) {{\n{ind}{loop}:\n{ind}if ({c1}) {{\n{ind}    if ({c2}) {{\n{ind}        {first}\n{ind}        {jump}\n{ind}    }}\n"
           f"{ind}    {ret}\n{ind}}} else {{\n{ind}    {copy}\n{ind}{step}:\n{ind}    {tail_stmt}\n{ind}    {other_goto}\n{ind}}}\n}}\n")
    if rng.random() < .1:
        src = src.replace("} else {", "}\n    else {", 1)
    if rng.random() < .05:
        src = src.replace("goto", "goto ", 1)
    if rng.random() < .05:
        src += "int g(void) { lab: if (a) { goto lab; } }\n"
    return [src, rng.choice(["func_80001"] * 9 + ["g", "other"])]


FUNCTIONS = {"goto_or_loop.variants": args}
