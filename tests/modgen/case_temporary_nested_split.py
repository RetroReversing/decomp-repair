"""Generators for case_temporary_nested_split (tests/module_diff.py): m2c-shaped switches whose cases nest or label their temporaries."""

CASES = [
    "    case {n}:\n        if (gA > 0.0f) {{\n            temp = gA - 1.0f;\n            if (temp < 0.0f) {{\n                gA = 0.0f;\n                tick();\n            }}\n        }}\n        break;\n",
    "    case {n}:\n        do {{\n            if (((temp = gB) <= 0.0f) || (temp >= 1.0f)) {{\n                gB = temp;\n            }}\n        }} while (0);\n        break;\n",
    "    case {n}:\n        temp = gA;\n        gB = temp;\n        break;\n",
    "    case {n}:\n        {{\n            temp = gB * 2.0f;\n            other((int) temp);\n        }}\n        break;\n",
    "    case {n}:\n        arg = 8;\n        done{n}:\n        other(arg);\n        break;\n",
    "    case {n}:\n        gB = temp;\n        break;\n",
    "    case {n}:\n        other((int) &temp);\n        break;\n",
    "    case {n}:\n        if (gA) {{\n            temp = 1.0f;\n        }}\n        other((int) temp);\n        break;\n",
    "    case {n}:\n        temp = gA;\n        done{n}:\n        other((int) temp);\n        break;\n",
    "    case {n}:\n        arg = 1;\n        break;\n",
    "    case {n}:\n        switch (arg) {{\n        case 1:\n            temp = 2.0f;\n            gA = temp;\n            break;\n        }}\n        break;\n",
    "    default:\n        temp = gA + gB;\n        tick();\n        break;\n",
    "    case 0x{n}:\n        if (temp == 1.0f) {{ tick(); }}\n        temp = 3.0f;\n        break;\n",
]
GOOD = [0, 1, 1, 2, 3, 3, 4, 9]


def args(rng):
    decl = rng.choice(["    f32 temp;\n"] * 20 + ["    f32 temp = 0.0f;\n", "    f32 temp[2];\n", "    f32 temp_1;\n"])
    arg = "    int arg;\n"
    pool = GOOD * 6 + list(range(len(CASES)))
    picks = [rng.choice(pool) for _ in range(rng.choice([1, 2, 3, 3, 4]))]
    body = "".join(CASES[i].format(n=k + 1) for k, i in enumerate(picks))
    pre = rng.choice([""] * 9 + ["    temp = 0.0f;\n"])
    post = rng.choice([""] * 9 + ["    gA = temp;\n"])
    src = ("typedef float f32;\nextern f32 gA;\nextern f32 gB;\nextern void tick(void);\nextern void other(int);\n\n"
           f"void step(int mode)\n{{\n{decl}{arg}{pre}    switch (mode) {{\n{body}    }}\n{post}}}\n")
    return [src, rng.choice(["step"] * 20 + ["nope"])]


FUNCTIONS = {"case_temporary_nested_split.variants": args}
