"""Generators for arm_shared_arg_inline: the module's menu shape with varied locals, arms and spoilers."""
from . import common


def variants(rng):
    ty = lambda: rng.choice(["void *", "void *", "s32 ", "u8 ", "volatile s32 ", "const void *", "u32 "])
    names = ["a", "b"]
    decls = "".join(f"    {ty()}{n};\n" for n in ["row", "col"] + names)
    if rng.random() < .1:
        decls += "    s32 q = 4;\n"
    out = f"void menu(void)\n{{\n{decls}    row = findRow(&gTable, 0x5B);\n    col = findRow(&gTable, 0x5C);\n"
    for n, other in zip(names, ["row", "col"]):
        e = rng.choice([f"{other} - 0x28", f"{other} + 4", f"{other}", "0x20", "*gp", f"{other}[1]", "f()", f"{other}->x", f"{n} + 1"])
        out += f"    {n} = {e};\n"
        cond = rng.choice(["gMode", "gCount == 2", f"{n}"]) if rng.random() < .9 else n
        then = rng.choice([f"pick({n}, {other}, 1);", f"pick({n}, 2);", "pick(1);", f"pick({n}, {n});"])
        els = rng.choice([f"place({n}, {other}, 1);", f"place({n});", "place(2);"])
        if rng.random() < .1:
            els = f"{other} = 1; " + els
        out += f"    if ({cond}) {{\n        {then}\n    }} else {{\n        {els}\n    }}\n"
        if rng.random() < .1:
            out += f"    use({n});\n"
    out += "}\n"
    if rng.random() < .05:
        out += common.c_text(rng, 4)
    return [out, rng.choice(["menu"] * 15 + ["gone"])]


FUNCTIONS = {"arm_shared_arg_inline.variants": variants}
