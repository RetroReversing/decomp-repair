"""Generators for address_param_copy_repairs (tests/module_diff.py): a parameter whose address a call took, then used twice in a block."""
from . import common


def source(rng, name):
    params = rng.choice(["s32 arg0, s32 arg1"] * 4 + ["u8 *arg0, s32 arg1", "unsigned int arg0", "arg0, arg1", "void", "f32 arg0, s32 arg1, s32 arg2"])
    first = rng.choice(["arg0"] * 6 + ["arg1", "arg2", "x"])
    call = rng.choice([f"temp_v0 = g(&{first}, arg1);", f"g(& {first});", f"g(&{first}x);", "temp_v0 = g(arg0);"])
    uses = [rng.choice(["h(arg0);"] * 6 + ["k(arg0, arg1);"] * 4 + ["m(arg0 == 3);", "n(arg1);", "arg0 = 1;", "arg0 += 2;", "p->arg0 = 1;", "q(&arg0);",
                        "z = arg0.x;", common.c_text(rng, 3)]) for _ in range(rng.randint(1, 4))]
    pad = lambda ind: "".join(f"{ind}{u}\n" for u in uses)
    shape = rng.choice([
        f"    {call}\n    if (temp_v0 == 0) {{\n{pad('        ')}    }}\n    return temp_v0;\n",
        f"    {call}\n{pad('    ')}",
        f"    {call}\n    if (a) {{\n{pad('        ')}    }} else {{\n{pad('        ')}    }}\n",
        f"    {call}\n    if (a) {{ h(arg0); }}\n    {{\n{pad('        ')}    }}\n",
        f"    {call}\n    if (a) {{\n        h(arg0);\n        while (b) {{\n            m(arg0);\n        }}\n    }}\n",
        f"    {call}\n    if (a) {{\n        x = 1; h(arg0);\n        m(arg0);\n    }}\n",
        f"    {call}\n    if (a) {{\n        h(arg0);\n        m(arg0);\n",
    ])
    return f"s32 {name}({params}) {{\n    s32 temp_v0;\n\n{shape}}}\n"


def args(rng):
    name = rng.choice(["func_80001000", "f", "draw"])
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"address_param_copy_repairs.variants": args}
