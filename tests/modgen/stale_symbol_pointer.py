"""Generators for stale_symbol_pointer (tests/module_diff.py): `P = ARRAY;` in one block, `*((U *) (((char *) P) + K))` read after it outside the block."""


def read(rng, p):
    cast = rng.choice(["u8", "u8", "s16", "u16", "s32", "u32", "int", "f32"])
    off = rng.choice(["0", "1", "2", "4", "0x6", "0x10", "3", "7"] + (["010"] if rng.random() < .05 else []))
    return f"*(({cast} *) (((char *) {p}) + {off}))"


def args(rng):
    name = rng.choice(["f"] * 9 + ["g"])
    el = rng.choice(["u8", "s8", "u16", "s32", "char", "f32"])
    arr = rng.choice(["sCounts", "gTab"])
    decls = f"extern {el} {arr}[];\n" + rng.choice(["", "extern u8 other[4];\n", f"extern s32 {arr}2[ ];\n"])
    p = rng.choice(["ptr", "q"])
    lines = [f"    if (done) {{ {p} = {arr}; {read(rng, p)} -= 1; }}"]
    for _ in range(rng.randint(0, 3)):
        lines.append(rng.choice(["    call();", "    x++;", f"    if (gone) {{ {read(rng, p)} += 2; }}", f"    {read(rng, p)} = 4;", f"    {p} = other;" if rng.random() < .3 else "    y = 1;", f"    z = *{p};", f"    {p} = {arr};"]))
    lines.append(f"    if (gone) {{ {read(rng, p)} -= 1; }}")
    src = f"{decls}void {name}(s32 done) {{\n    u8 *{p};\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("*ptr;", "*ptr; *ptr,")
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"stale_symbol_pointer.variants": args}
