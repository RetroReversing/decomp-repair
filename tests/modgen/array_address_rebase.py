"""Generators for array_address_rebase (tests/module_diff.py): `extern u8 D_xxxxxxxx[];` declarations (some repeated, far apart, other types) and a body
passing their addresses to calls, with indexed, `&`, `sizeof` and outside uses that make the repair refuse."""
NAME = "func_80001234"


def variants(rng):
    base = rng.choice([0x80001000, 0x800A0000, 0x80003F00])
    count = rng.randint(1, 5)
    syms = []
    for _ in range(count):
        off = rng.choice([0, 0x10, 0xF0, 0x150, 0x400, 0xFFF, 0x1000, 0x1800, 0x20])
        syms.append(f"D_{base + off:08X}" if rng.random() < .8 else f"D_{base + off:08x}")
    decls = ""
    for s in syms:
        ty = rng.choice(["u8"] * 6 + ["s8", "char", "unsigned char", "s32", "u16"])
        decls += rng.choice([f"extern {ty} {s}[];\n"] * 6 + [f"  extern {ty}  {s} [ ] ;\n", f"extern {ty} {s}[4];\n"])
    if rng.random() < .1:
        decls += decls.splitlines(True)[0]
    calls = ""
    for _ in range(rng.randint(1, 6)):
        s = rng.choice(syms)
        form = rng.choice(["{s}"] * 8 + ["{s}[2]", "&{s}", "sizeof({s})", "sizeof {s}", "& {s}", "{s} + 1"])
        calls += f"    f({form.format(s=s)}, {rng.choice(['0', '1', 'x'])});\n"
    if rng.random() < .1:
        calls += "    asm(\"nop\");\n"
    outside = ""
    if rng.random() < .1:
        outside = f"void other(void) {{ g({rng.choice(syms)}); }}\n"
    src = f"{decls}void {NAME}(void) {{\n{calls}}}\n{outside}"
    return [src, NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"array_address_rebase.variants": variants}
