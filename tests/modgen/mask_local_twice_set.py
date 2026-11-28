"""Generators for mask_local_twice_set (tests/module_diff.py): `L &= K;` statements with wide, narrow and malformed masks."""
NAME = "run"

LHS = ["(*(s32 *)((char *)(p) + 0x58))", "p->flags", "x", "arr[i]", "foo(a)->b", "g++", "y--", "*(u32 *)(q + 4)", "if_x", "(*(f()))"]
MASKS = ["-0x1C1", "- 0x1C1", "~0x1C0", "~ 7", "0xFFFFFE3F", "0x12345", "123456", "0xFF", "255", "0xFFFF", "0x10000u", "-5", "1234567890", "0123456", "000000"]


def variants(rng):
    lines = []
    for _ in range(rng.randint(1, 8)):
        if rng.random() < .8:
            ind = rng.choice(["    ", "  ", "\t"])
            mask = rng.choice(MASKS)
            if mask == "0123456" and rng.random() < .8:
                mask = "0x12345"
            lines.append(f"{ind}{rng.choice(LHS)} &= {mask}{rng.choice(['', '', 'u', 'L'])};")
        else:
            lines.append(rng.choice(["    foo();", "    if (a) b &= 0x123456;", "    return;", "    else c &= -2;"]))
    if rng.random() < .05:
        lines.append("    andMask = 1;")
    src = f"void {NAME}(s32 *p)\n{{\n" + "\n".join(lines) + "\n}\n"
    return [src, NAME, ""]


FUNCTIONS = {"mask_local_twice_set.variants": variants}
