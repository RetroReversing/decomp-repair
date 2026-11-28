"""Generators for global_base_before_index (tests/module_diff.py): an index statement then repeated `G + off` reads before a call."""


def args(rng):
    g = rng.choice(["gObj", "D_8000", "gTab"])
    h = rng.choice(["gOther", "gTab2"])
    off = rng.choice(["off", "idx", "i"])
    typ = rng.choice(["char *", "s32 *", "const u8 *", "volatile s32 *", "void *"])
    decl = f"extern {typ}{g};\n" + rng.choice(["", f"extern s32 *{h};\n", "extern s32 arr[];\n"])
    where_header = rng.random() < .3
    rhs = rng.choice([f"arg0 * 0xD4", f"arg0 << 2", f"arg0 * 4 + {g}", "arg0 + 1", f"k * {rng.choice(['2', '8'])}"])
    def use():
        return rng.choice([f"{g} + {off}", f"{off} + {g}", f"{g}+{off}+4", f"({g} + {off})", f"{h} + {off}", f"{g}[{off}]"])
    lines = [f"    {off} = {rhs};"]
    for _ in range(rng.randint(1, 4)):
        lines.append(rng.choice([f"    x = *(s16 *)({use()} + 0x96);", f"    y = {use()};", f"    {g} = 0;" if rng.random() < .1 else f"    z = {use()};", f"    {g}++;" if rng.random() < .05 else "    w = 1;"]))
    lines.append(rng.choice([f"    call(1, {use()});", f"    foo({use()});", "    bar();"]))
    lines.append(f"    q = {use()};")
    if rng.random() < .15:
        lines.insert(0, f"    {off} = {rng.choice(['0', 'a1 * 3'])};")
    name = rng.choice(["f"] * 9 + ["g"])
    src = ("" if where_header else decl) + f"void {name}(s32 arg0) {{\n    s32 {off};\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = src.replace(f"{g}_base", f"{g}_x")
    if rng.random() < .05:
        src += f"s32 {g}_base;\n"
    return [src, name, decl if where_header else rng.choice(["", ""]) ]


FUNCTIONS = {"global_base_before_index.variants": args}
