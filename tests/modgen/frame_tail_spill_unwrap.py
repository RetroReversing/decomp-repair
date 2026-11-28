"""Generators for frame_tail_spill_unwrap (tests/module_diff.py)."""
TYPES = ["s32", "u32", "f32", "unsigned int", "signed char", "void *", "s32 *", "u8", "struct Foo", "union U", "int*"]
FIELDS = ["sp174", "sp17C", "sp184", "sp18C", "local", "x", "pad10", "pad20"]


def member(rng, i):
    r = rng.random()
    indent = rng.choice(["    ", "    ", "\t", ""])
    if r < .25:
        return f"{indent}u8 pad{i:X}[{rng.choice([4, 8, 12, 0x10, 0x18, 3, 0, 100])}];"
    if r < .3:
        return f"{indent}s32 data{i}[{rng.choice([2, 8])}];"
    typ = rng.choice(TYPES) if rng.random() < .3 else rng.choice(["s32", "f32", "u32"])
    field = f"sp{0x174 + 8 * i:X}" if rng.random() < .7 else rng.choice(FIELDS)
    sp = rng.choice([" ", " ", "", "  "])
    line = f"{indent}{typ}{sp}{field};"
    if not typ.endswith("*") and sp == "":
        line = f"{indent}{typ} {field};"
    return line + rng.choice(["", "", " "])


def variants(rng):
    n = rng.randint(0, 8)
    ms = [member(rng, i) for i in range(n)]
    if rng.random() < .5 and n >= 2:  # a clean shape: pad then scalars
        ms = ["    s32 first;", "    u8 pad8[0x18];"] + [f"    s32 sp{0x174 + 8 * i:X};" for i in range(rng.randint(1, 5))]
    name = rng.choice(["local", "frame", "sp"])
    indent = rng.choice(["", "", "    ", "\t"])
    close = indent if rng.random() < .95 else indent + " "
    struct = f"{indent}struct {{\n" + "".join(m + "\n" for m in ms) + f"{close}}} {name};\n"
    uses = []
    for m in ms:
        if rng.random() < .5:
            f = m.replace(";", "").split()[-1].split("[")[0].lstrip("*")
            uses.append(rng.choice([f"    {name}.{f} = 1;", f"    x = {name}.{f};", f"    p = &{name}.{f};", f"    p = & ( {name}.{f});",
                                    f"    y = {name}.{f}x;", f"    z = other.{f};", f"    w = {f};"]))
    text = rng.choice(["", "void f(void) {\n"]) + struct + "\n".join(uses) + rng.choice(["", "\n}\n"])
    if rng.random() < .1:
        text = text + text
    return [text, "f"]


FUNCTIONS = {"frame_tail_spill_unwrap.variants": variants}
