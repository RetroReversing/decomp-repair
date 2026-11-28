"""Generators for result_register_named_local (tests/module_diff.py): `X = E + X;` followed by one read of `X` in a block, with a
declared `temp_v0`/`var_v0` local that is used elsewhere."""
from . import common


def args(rng):
    x = rng.choice(["sum", "acc", "total"])
    z1 = rng.choice(["temp_v0", "var_v0", "temp_v1", "var_v1"])
    ty = rng.choice(["s32", "u32", "int", "long", "s32", "u16"])
    lines = []
    lines.append(f"    {ty} {x};") if rng.random() < .93 else None
    if rng.random() < .93:
        lines.append(f"    {rng.choice(['s32', 'int', 'u32'])} {z1};")
    if rng.random() < .3:
        lines.append(f"    s32 {rng.choice(['temp_v0', 'var_v0', 'temp_v1'])};")
    lines.append(f"    {z1} = arg0;" if rng.random() < .9 else "    other = 1;")
    add = rng.choice(["f", "a * 2", "arg1", "g(1)", "(arg0 & 3)"])
    form = rng.choice([f"{x} = {add} + {x};", f"{x} = {x} + {add};", f"{x} = {x} + {add};  ", f"  {x} = {add}+{x};", f"{x} = {add} - {x};"])
    read = rng.choice([f"out[i] = {x} & 0xFFE;", f"y = {x};", f"{x} = 4;", f"y = {x} + {x};", "y = 1;"])
    block = rng.choice([f"    for (i = 0; i < 4; i++) {{\n        {form}\n        {read}\n    }}",
                        f"    if (c) {{\n        {form}\n        {read}\n    }}",
                        f"    {{\n        {form}\n        {read}\n        {rng.choice([z1 + ' = 2;', ''])}\n    }}",
                        f"    {form}\n    {read}"])
    lines.append(block)
    if rng.random() < .5:
        lines.append(f"    {rng.choice([f'z = {x};', f'{x} = 0;', 'z = 1;', f'if ({x} == 2) z = 0;'])}")
    if rng.random() < .35:
        lines.append(f"    q = {z1};")
    if rng.random() < .05:
        lines.insert(0, "    volatile int v;")
    if rng.random() < .1:
        lines.append("    " + common.c_text(rng, 4))
    rng.shuffle(lines) if rng.random() < .08 else None
    name = "func_80001234" if rng.random() < .95 else "missing"
    src = rng.choice(["", "void other(void) { x = 1; }\n"]) + "void func_80001234(s32 arg0, s32 arg1) {\n" + "\n".join(lines) + "\n}\n"
    return [src, name]


FUNCTIONS = {"result_register_named_local.variants": args}
