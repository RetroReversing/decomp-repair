"""Generators for flag_word_bitfield_repairs (tests/module_diff.py): a struct with a u32 flag word and a masked update."""


def args(rng):
    mask = rng.choice(["~0xfc"] * 3 + ["0xFFFFFF03", "~0x1c", "~0xFF00", "~0xf0", "~0x3", "0xfffff000", "~0x1C0", "0xFF00FFFF", "~0x5", "0x0", "~0", "0xFF000000", "~0xFF000000", "010"][:])
    if rng.random() < .85 and mask in ("0x0", "~0", "010", "~0x5", "0xFF00FFFF"):
        mask = "~0xfc"
    value = rng.choice(["0x1c"] * 3 + ["0x4", "0x1", "0xf0", "0x1000", "0", "0xff"])
    ptr = rng.choice(["p"] * 6 + ["q"])
    word = rng.choice(["u32"] * 4 + ["s32", "unsigned int", "int", "u16"])
    byte = rng.choice(["", "", f"    *(u8 *){'&'}{ptr}->flags = v;\n", f"    *(u8 *)&{ptr}->flags = v + 1;\n", f"    *(volatile u8 *)&{ptr}->flags = v;\n"])
    vol = rng.choice(["volatile ", "volatile ", "", "volatile struct "])
    local_form = rng.random() < .8
    if local_form:
        src = "flags"
        decl = rng.choice(["    u32 flags;\n"] * 4 + ["    int flags;\n", ""])
        read = f"    flags = {ptr}->flags;\n"
    else:
        src = f"{ptr}->flags"
        decl, read = "", ""
    first = rng.choice(["    p->a = x;\n", "    p->b = y + 1;\n", "", "    p->a = x;\n"])
    lit = rng.choice(["    p->c = 5;\n", "    p->c = 0x10;\n", "    p->a = 7;\n", "    p->c = 5;\n", ""])
    other = rng.choice(["", "", "", "", "", "    y = flags;\n"])
    if rng.random() < .1:
        lit, first = first, lit
    stmt = f"    {ptr}->flags = ({src} & {mask}) | {value};\n"
    members = "    " + word + " flags;\n" if rng.random() < .93 else ""
    head = f"struct S {{\n{members}    u32 a;\n    u32 b;\n    u32 c;\n}};\n"
    kw = "struct S" if "struct" not in vol else "S"
    src_text = f"{head}void f(int v)\n{{\n    {vol}{kw} *{ptr};\n{decl}{read}{first}{stmt}{other}{byte}{lit}}}\n"
    if rng.random() < .03:
        src_text = "#define X 1\n" + src_text
    return [src_text, rng.choice(["f"] * 15 + ["g"])]


FUNCTIONS = {"flag_word_bitfield_repairs.variants": args}
