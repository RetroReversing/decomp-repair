"""Generators for offset_base_local_repairs (tests/module_diff.py): `i + (p - K)` sums over a pointer local, varied."""
NAMES = ["f", "func_80001000"]


def variants(rng):
    name = rng.choice(NAMES)
    ind = rng.choice(["  ", "    ", "\t"])
    p = rng.choice(["p", "base", "temp_a1"])
    i = rng.choice(["i", "idx"])
    k = rng.choice(["0x115", "21", "0X10", "0x115"])
    form = rng.choice([f"{i} + ({p} - {k})", f"({p} - {k}) + {i}", f"{i} + ( {p}-{k} )", f"{i} + ({p} - {k})"])
    lhs = rng.choice(["x", "*out", "if (x)", "return", "for (x = 0;;)", "x", "x"])
    stmt = {"if (x)": f"if (x) y = {form};", "return": f"return {form};", "for (x = 0;;)": f"for (x = {form};;) {{}}"}.get(lhs, f"{lhs} = {form};")
    tp = rng.choice(["u8 *", "const char *", "struct S *", "int *", "unsigned char *", "void *"])
    decl = f"{ind}{tp}{p};\n" if rng.random() < .93 else ""
    extra = ""
    if rng.random() < .2:
        extra = f"{ind}y = {rng.choice(['a', 'b'])} + ({p} - 0x20);\n"
    if rng.random() < .05:
        extra += f"{ind}int __repair_offset;\n"
    source = f"void {name}(int {i})\n{{\n{decl}{ind}int x;\n{extra}{ind}{stmt}\n}}\n"
    if rng.random() < .05:
        source = source.replace("{", "{ /* c */", 1)
    return [source, name if rng.random() < .97 else "zz"]


FUNCTIONS = {"offset_base_local_repairs.variants": variants}
