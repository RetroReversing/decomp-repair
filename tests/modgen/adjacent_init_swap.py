"""Generators for adjacent_init_swap (tests/module_diff.py)."""
NAMES = ["a", "b", "p", "q", "gPlayerActor", "gPlayerActo", "r", "tbl", "idx"]
DECLS = ["void *{n} = NULL;", "u8 *{n} = 0;", "s32 {n} = 1;", "{n} = NULL;", "{n} = 0;", "unsigned int {n} = 0x10;",
         "struct Foo *{n} = NULL;", "const s16 {n} = -3;", "s32 {n} = other;", "{n} = f(1);", "s32 {n};"]


def args(rng):
    lines = []
    for _ in range(rng.randint(0, 6)):
        n = rng.choice(NAMES)
        lines.append(rng.choice(["  ", "  ", "\t"]) + rng.choice(DECLS).format(n=n))
        if rng.random() < .15:
            lines.append("  /* gap */")
        if rng.random() < .1:
            lines.append("")
    if rng.random() < .3:
        lines.insert(rng.randint(0, len(lines)), "  while (x) {")
        lines.append("  }")
    src = "void handler(void)\n{\n" + "\n".join(lines) + "\n  return;\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"])]


FUNCTIONS = {"adjacent_init_swap.variants": args}
