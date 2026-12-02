"""Generators for string_walk_index (tests/module_diff.py): pointer loops over a buffer with `base + N` end tests."""
from .common import mutate


def args(rng):
    p, base, n = rng.choice([("p", "text", "n"), ("cur", "buf", "len"), ("p", "text", "size")])
    end = rng.choice([f"(char *) ((u32) {n} + (u32) {base})", f"{base} + {n}", f"{n} + {base}", f"(u8 *)({base} + {n})",
                      f"({base}) + {n}", f"{base} + ({n} - 1)", f"{n}"])
    step = rng.choice([f"{p} += 1;", f"{p}++;", f"++{p};", f"{p} = {p} + 1;"])
    arm = rng.choice([f"if (c == 1) {{ {p} += 1; }}", f"if (c == 2) {{ use({p}); {step} }}", f"if (c) {{ d = {p}[1]; {step} }}",
                      f"if (c) {{ d = *{p}; }}", f"d = *({p} + 1);", ""])
    ptr_t = rng.choice(["char", "u8", "unsigned char"])
    decl = rng.choice([f"    {ptr_t} *{p};\n", f"    {ptr_t} *{p};", f"    const {ptr_t} *{p};\n"])
    if rng.random() < .55:
        body = f"    {p} = {base};\n    do {{\n        c = *{p};\n        {step}\n        {arm}\n    }} while ({p} < {end});\n"
    else:
        body = (f"    for ({p} = {base}; {p} < {end}; {p}++) {{\n        c = *{p};\n        {arm}\n    }}\n")
    src = f"int f({ptr_t} *{base}, int {n}) {{\n    int c, d;\n{decl}{body}    return c;\n}}\n"
    src = mutate(rng, src, [(f"{base} + {n}", f"{base} - {n}"), ("do {", "do { i = 0;"), ("volatile", "volatile"), ("c = *", "c = &*"),
                            ("return c", f"return {p}"), ("\n    int c", "\n    volatile int c"), ("int f", "int g"),
                            (f"{p} < ", f"{p} != ")])
    return [src, rng.choice(["f"] * 9 + ["h"]), ""]


FUNCTIONS = {"string_walk_index.variants": args}
