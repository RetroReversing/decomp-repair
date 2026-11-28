"""Generators for case_split_repairs (tests/module_diff.py): switches with stacked case labels over plain bodies and refusing shapes."""
NAME = "run"
BODIES = ["        f({n});\n        break;\n", "        g();\n        return {n};\n", "        x = {n};\n        y = 2;\n        break;\n", "        return;\n",
          "        if (a) {{\n            f();\n        }}\n        break;\n", "        lbl:\n        break;\n", "        f();\n", "\n        break;\n",
          "        h();\n        default:\n        break;\n", "        a = 1;  /* break; */\n        break;\n"]


def variants(rng):
    arms = []
    for n in range(rng.randint(1, 4)):
        for _ in range(rng.randint(1, 3)):
            lab = rng.choice(["    case {v}:", "    case {v}: ", "\tcase 0x{v}:", "    case {v}: /* c */", "    case {v}:  // x", "    case A + {v}:"]).format(v=rng.randint(0, 40))
            arms.append(lab + "\n")
        arms.append(rng.choice(BODIES).format(n=n))
    if rng.random() < .7:
        arms.append("    default:\n        break;\n")
    src = "void " + NAME + "(void)\n{\n    switch (v) {\n" + "".join(arms) + "    }\n}\n"
    if rng.random() < .05:
        src = src.replace("\n", "\r\n")
    return [src, NAME if rng.random() < .95 else "other"]


FUNCTIONS = {"case_split_repairs.variants": variants}
