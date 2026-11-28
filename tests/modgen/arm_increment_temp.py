"""Generators for arm_increment_temp (tests/module_diff.py): display-list cursor bumps `G = P + K;` in several arms."""
NAME = "run"


def variants(rng):
    ptr = rng.choice(["dl", "gfx", "cur"])
    ty = rng.choice(["Gfx *", "u32 *", "unsigned char *", "struct S *", "Gfx  *", "Gfx\t*", "Gfx **", "s32"])
    glob = rng.choice(["D_cursor", "g_next"])
    arms = []
    for _ in range(rng.randint(1, 4)):
        g = glob if rng.random() < .85 else "D_other"
        p = ptr if rng.random() < .9 else "x"
        step = rng.choice(["1", "0x8", "16u", "2"])
        ind = rng.choice(["    ", "        ", "\t"])
        arms.append(f"{ind}{g} = {p} + {step};")
    decls = rng.choice([f"    {ty}{ptr};\n", f"    {ty} {ptr};\n", f"    s32 a;\n    {ty}{ptr};\n    u8 b[4];\n", ""])
    if rng.random() < .1:
        decls += f"    int {glob};\n"
    mid = rng.choice(["", "    x = 1;\n"])
    ret = rng.choice(["", "    foo();\n"])
    body = ""
    for a in arms:
        body += f"    if (c) {{\n{a}\n    }}\n"
    src = f"void {NAME}(void)\n{{\n{decls}{mid}{body}{ret}}}\n"
    if rng.random() < .05:
        src = src.replace("D_cursor", "cursor_next")
    return [src, NAME]


FUNCTIONS = {"arm_increment_temp.variants": variants}
