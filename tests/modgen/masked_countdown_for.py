"""Generators for masked_countdown_for (tests/module_diff.py): m2c's rotated masked countdown loops."""
NAME = "f"

BODIES = ["temp = {v} * 4;\n        {c} -= 1;\n        table[{v}] = table[{v} - 1];\n        g(temp);",
          "{c}--;\n        table[{v}] = 0;",
          "table[{v}] = 1;\n        --{c};\n        table[{v} - 1] = 2;",
          "g({c});\n        {c} -= 1;",
          "{c} -= 1;\n        {c} -= 1;",
          "temp = {v};\n        if (x) {{ break; }}\n        {c} -= 1;",
          "{b} = 3;\n        {c} -= 1;",
          "temp = {v} + 1;\n        {c} -= 1;"]


def loop(rng, c, v, b, start, indent):
    mask = rng.choice(["0xFFFF", "0xFFFF", "0xFF", "0xFFFF"])
    body = rng.choice(BODIES).format(c=c, v=v, b=b)
    cast = rng.choice(["(u32) ", "", "(u32) "])
    guard_n = start if rng.random() < .93 else str(int(start) + 1) if start.isdigit() else start
    u = rng.choice(["U", "", "U"])
    last = f"{indent}    {v} = {c} & {mask};" if rng.random() < .93 else f"{indent}    {v} = {c} & 0xFF;"
    ext = f"{indent}    {rng.choice(['', '', 'g(1);\n'])}" if rng.random() < .1 else ""
    return (f"{indent}{c} = {start};\n{indent}if ({b} < {guard_n}{u}) {{\n{indent}    {v} = {start} & {mask};\n{indent}    do {{\n"
            f"{indent}        {body}\n{last}\n{indent}    }} while ({b} < {cast}({c} & {mask}));\n{indent}}}\n{ext}")


def variants(rng):
    n = rng.choice([1, 1, 2])
    decls, loops = "", ""
    for k in range(n):
        c, v, b = f"var_s{k}", f"var_v{k}", f"var_a{k}"
        t = rng.choice(["s32", "s32", "int", "u32", "unsigned int"])
        decls += f"    {t} {c};\n    {rng.choice(['s32', 's32', 'u32', 'u8'])} {v};\n"
        start = rng.choice(["9", "9", "0x10", "3"])
        loops += loop(rng, c, v, b, start, "    ")
    if rng.random() < .1:
        loops += "    g(var_s0);\n"
    src = f"void {NAME}(u32 var_a0, u32 var_a1) {{\n{decls}\n{loops}}}\n"
    return [src, NAME]


FUNCTIONS = {"masked_countdown_for.variants": variants}
