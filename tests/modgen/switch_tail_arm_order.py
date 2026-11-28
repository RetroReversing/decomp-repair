"""Generators for switch_tail_arm_order (tests/module_diff.py): a void function whose switch ends and a shared tail follows."""
from . import common


def source(rng, name):
    n = rng.randint(1, 5)
    arms = []
    for k in range(n):
        end = rng.choice(["break;", "break;", "return;", "break;", "if (c) {\n            break;\n        }\n        return;"] if rng.random() < .1 else ["break;", "return;", "break;"])
        label = rng.choice([f"case {k}:", f"case {k}:", f"case {k}: case {k + 10}:", f"case {k}:\n    case {k + 20}:"])
        arms.append(f"    {label}\n        {rng.choice(['a', 'b', 'c'])}{k}();\n        {end}\n")
    if rng.random() < .1:
        arms.insert(rng.randint(0, len(arms)), "    case 99:\n    case 98:\n        break;\n")
    default = "" if rng.random() < .1 else rng.choice(["    default:\n        return;\n", "    default:\n        break;\n", "    default:\n        d();\n        return;\n"])
    tail = rng.choice(["G += 1;", "G += 1;\n    H = 2;", "G += 1;", "x();", "return;", "if (G) { G = 0; }", "G += 1;\n    H = 2;\n    I = 3;\n    J = 4;\n    K = 5;", ""])
    ret = rng.choice(["void", "void", "void", "s32"])
    nested = rng.choice(["", "", "", "    case 55:\n        switch (u) {\n        case 1:\n            break;\n        }\n        return;\n"])
    return f"{ret} {name}(s32 v) {{\n    switch (v) {{\n{''.join(arms)}{nested}{default}    }}\n    {tail}\n}}\n"


def args(rng):
    name = rng.choice(["f", "func_80001000"])
    return [source(rng, name if rng.random() < .95 else "other"), name]


FUNCTIONS = {"switch_tail_arm_order.variants": args}
