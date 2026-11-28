"""Generators for flag_word_bitfield_repairs (tests/module_diff.py): a struct with a u32 flag word and a masked update."""


def args(rng):
    mask = rng.choice(["0xfc", "~0xfc", "0xFFFFFF03", "~0x1c", "~0xFF00", "0x0", "~0", "0xFF000000", "~0xFF000000", "~0xf0", "~0x3", "~0x5", "0xfffff000", "010"])
    value = rng.choice(["0x1c", "0x1c", "0x4", "0x1", "0xf0", "0x1000", "0", "0xff"])
    src = rng.choice(["flags", "flags", "p->flags", "p->other", "q"])
    ptr = rng.choice(["p", "p", "q"])
    word = rng.choice(["u32", "u32", "s32", "unsigned int", "int", "u16"])
    member_count = rng.choice([1, 1, 1, 2, 0])
    members = ""
    for _ in range(member_count):
        members += f"    {word} flags;\n"
    byte = rng.choice(["", "", f"    *(u8 *)&p->flags = v;\n", f"    *(volatile u8 *)&p->flags = v + 1;\n"])
    vol = rng.choice(["volatile ", "volatile ", "", "volatile struct "])
    decl = rng.choice([f"    u32 {src};\n", f"    {src};\n", "", f"    u32 {src};\n"]) if "->" not in src else ""
    read = f"    {src} = p->flags;\n" if "->" not in src and rng.random() < .85 else ""
    first = rng.choice(["    p->a = x;\n", "    p->b = y + 1;\n", ""])
    lit = rng.choice(["    p->c = 5;\n", "    p->c = 0x10;\n", "    p->a = 7;\n", "", ""])
    other = rng.choice(["", "    y = flags;\n", "    z = flags + 1;\n"])
    if rng.random() < .1:
        lit, first = first, lit
    stmt = f"    {ptr}->flags = ({src} & {mask}) | {value};\n"
    head = f"struct S {{\n{members}    u32 a;\n    u32 b;\n    u32 c;\n}};\n"
    src_text = (f"{head}void f(int v)\n{{\n    {vol}struct S *{ptr};\n{decl}{read}{first}{stmt}{other}{byte}{lit}}}\n")
    if rng.random() < .05:
        src_text = "#define X 1\n" + src_text
    return [src_text, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"flag_word_bitfield_repairs.variants": args}
