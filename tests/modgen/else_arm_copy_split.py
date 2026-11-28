"""Generators for else_arm_copy_split: `y = x; if (..) { y = ...; } else if/else ...` with later reuse of x."""
import random


def src(rng):
    y, x = rng.choice([("y", "x")] * 8 + [("a", "b"), ("v", "v")])
    then = rng.choice([f"{y} = {x} + w;"] * 6 + [f"{y} = {y} + w;", f"{y} = w;", f"{x} = 3; {y} = w;", f"g({y});"])
    other = rng.choice([f"{y} -= w;"] * 3 + [f"gOut = {y};", f"if (w < {y}) {{ {y} -= w; }}", f"{x} += 1;"])
    chain = rng.choice([f"}} else {{\n        {other}\n    }}"] + [f"}} else if (w < {y}) {{\n        {other}\n    }}", f"}} else {{\n        {other}\n    }}", "}", "}",
                        f"}} else if (w < {y}) {{\n        {other}\n    }} else {{\n        {y} = 0;\n    }}", f"}} else {y} = 4;"])
    later = rng.choice([f"{x} = (u32) f;", f"{x} = w * 3;", f"{x} = w * 3;", f"{x} = w * 3;", f"{x} += 2;", f"{x} = {x} + 1;", "", f"gOut = {x};", f"{x} = 1; {x} = 2;"])
    decl = rng.choice([f"s32 {x}, {y};"] * 3 + [f"s32 {x};\n    s32 {y};", f"u32 {x}, {y};", f"s32 {y};", f"f32 {x}, {y};"])
    cond = rng.choice([f"{x} < 0", "w", f"{x} < w"])
    s = (f"void f(s32 c, s32 w) {{\n    {decl}\n    {x} = c + 1;\n    {rng.choice([f'{y} = {x};', f'{y} = {x};', f'{y} = c;', f'{y} = {x}; '])}\n"
         f"    if ({cond}) {{\n        {then}\n    {chain}\n    gOut = {y};\n    {later}\n    gOut = {x};\n}}\n")
    if rng.random() < .05:
        s = s.replace("{", "{ #if 1", 1)
    return s


def args(rng):
    return [src(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"else_arm_copy_split.variants": args}
