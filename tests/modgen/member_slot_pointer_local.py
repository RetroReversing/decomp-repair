"""Generators for member_slot_pointer_local: m2c's `*((void **) (((char *) base) + 0x418))` read twice in a block, in loops and plain blocks."""
from .wave3_m_common import func

TYPES = ["void *", "s32 *", "u8 *", "void **", "unsigned int *", "struct Foo  *"]


def acc(rng, ty, base, off):
    sp = rng.choice(["", " ", "  "])
    return f"*(({ty}{sp}) (((char *) {base}) + {off}))"


def variants(rng):
    ty = rng.choice(TYPES)
    base = rng.choice(["base", "obj", "arg0"])
    offs = rng.choice([["0x418", "0x418", "0x41C"], ["0x10", "0x10", "0x10"], ["16", "16", "24"], ["0x418", "0x418", "0x418"]])
    use = lambda: acc(rng, ty, base, rng.choice(offs))  # noqa: E731
    stmts = [f"if ({use()} == NULL) {{\n            {use()} = make();\n            use({use()}, 1);\n        }}",
             f"foo({use()});", f"{use()} = 3;", f"x = {use()} + {use()};"]
    n = rng.randint(1, 4)
    chosen = [rng.choice(stmts) for _ in range(n)]
    if rng.random() < .1:
        chosen.append(f"{base} = next({base});")
    if rng.random() < .1:
        chosen.append(f"{base}++;")
    if rng.random() < .1:
        chosen.append(f"foo(&{base});")
    inner = "\n        ".join(chosen)
    shape = rng.randrange(5)
    if shape == 0:
        body = f"    do {{\n        {inner}\n    }} while (n--);"
    elif shape == 1:
        body = f"    for (i = 0; i < 4; i++) {{\n        {inner}\n    }}"
    elif shape == 2:
        body = f"    if (a) {{\n        {inner}\n    }}"
    elif shape == 3:
        body = f"    while (a) {{\n        if (b) {{\n        {inner}\n        }}\n        {use()} = 1;\n    }}"
    else:
        body = f"    {{\n        {inner}\n    }}\n    {{\n        {use()} = 2;\n        {use()} = 3;\n    }}"
    if rng.random() < .1:
        body += f"\n    int {base}_slot_418;"
    if rng.random() < .03:
        body = body.replace("0x418", "010", 1)
    return [func(rng, body), "func_80001234" if rng.random() < .97 else "nothere"]


FUNCTIONS = {"member_slot_pointer_local.variants": variants}
