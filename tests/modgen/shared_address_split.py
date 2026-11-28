"""Generators for shared_address_split (tests/module_diff.py): `extern u8 D_xxxxxxxx[];` passed on two or more times, with neighbouring symbols named (or not) at the usual stack sizes."""
NAME = "func_80001234"


def variants(rng):
    base = rng.choice([0x80003000, 0x80010000, 0x80002000, 0x1000, 0x400])
    main = f"D_{base:08X}"
    decls = rng.choice([f"extern u8 {main}[];\n"] * 8 + [f"extern char {main}[4];\n", f"  extern s8 {main} [ ] ;\n"])
    for step in (0x1000, 0x800, 0x400, 0x2000):
        if rng.random() < .25:
            decls = f"extern u8 D_{base - step:08X}[];\n" + decls
    if rng.random() < .1:
        decls += f"extern u8 D_{base - 0x1000:08x}[];\n"
    calls = ""
    for _ in range(rng.choice([1, 2, 2, 3, 3, 4])):
        form = rng.choice(["{s}"] * 12 + ["{s}[2]", "&{s}", "sizeof({s})"])
        calls += f"    f({form.format(s=main)}, {rng.choice(['0', '1', 'x'])});\n"
    if rng.random() < .1:
        calls += "    asm(\"nop\");\n"
    outside = f"void other(void) {{ g({main}); }}\n" if rng.random() < .1 else ""
    return [f"{decls}void {NAME}(void) {{\n{calls}}}\n{outside}", NAME if rng.random() < .96 else "zz"]


FUNCTIONS = {"shared_address_split.variants": variants}
