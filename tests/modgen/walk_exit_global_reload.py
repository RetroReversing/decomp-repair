"""Generators for walk_exit_global_reload (tests/module_diff.py): a list walk `v = G; ...; if (v ...)`, with and without target assembly."""
from . import common


def source(rng, name):
    g = rng.choice(["D_80117420", "gHead"])
    v = rng.choice(["var_v1", "head"])
    pre = rng.choice([f"extern void *{g};\nextern void *D_80117424;\n\n", f"extern void *{g};\n\n", f"extern void *{g};\n\n", "", f"void *{g};\n\n"])
    local = rng.choice([""] * 6 + [f"    void *{g};\n"])
    walk = rng.choice([
        f"    if ({v} != NULL) {{\n        do {{\n            {v} = M2C_FIELD({v}, void **, 0x48);\n        }} while ({v} != NULL);\n    }}\n",
        f"    if ({v} != NULL) {{\n        do {{\n            {v} = M2C_FIELD({v}, void **, 0x48);\n        }} while ({v} != NULL);\n    }}\n",
        f"    if ({v} != NULL) {{\n        do {{\n            {v} = M2C_FIELD({v}, void **, 0x48);\n        }} while ({v} != NULL);\n    }}\n",
        f"    do {{\n        {v} = M2C_FIELD({v}, void **, 0x48);\n    }} while ({v} != NULL);\n",
        f"    while ({v} != NULL) {{\n        {v} = {v}->next;\n    }}\n",
        f"    if (x) {{\n        {v} = 0;\n    }}\n",
        f"    if ({v} != NULL) {{\n        do {{\n            {v} = M2C_FIELD({v}, void **, 0x48);\n        }} while ({v} != NULL);\n    }} else {{\n        x = 1;\n    }}\n",
    ])
    test = rng.choice([f"    if ({v} != NULL) {{\n        {g} = M2C_FIELD({v}, void **, 0x48);\n    }}\n"] * 4 + [f"    if (x) {{\n        y = 1;\n    }}\n",
                       f"    if ({v}) {{\n        {g} = 0;\n    }}\n", f"    return {v};\n"])
    head = rng.choice([f"    {v} = {g};\n"] * 8 + [f"    {v} = {v};\n", f"    {v} = x;\n"])
    return f"{pre}void *{name}(void) {{\n    void *{v};\n{local}\n{head}{walk}{test}    return {v};\n}}\n", g


def asm_for(rng, g):
    n = rng.choice([0, 1, 2, 3])
    return "".join(f"lui $v1, %hi({g})\nlw $v1, %lo({g})($v1)\n" for _ in range(n)) + rng.choice(["", "sw $v1, %lo(x)($at)\n"])


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    src, g = source(rng, name if rng.random() < .95 else "other")
    asm = rng.choice([None, "", asm_for(rng, g), asm_for(rng, g), asm_for(rng, g)])
    return [src, name, asm]


FUNCTIONS = {"walk_exit_global_reload.variants": args}
