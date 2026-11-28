"""Generators for unaligned_stack_struct_copy (tests/module_diff.py): runs of m2c unaligned word copies with mutations."""


def copy(rng, dest, base, off):
    cast = rng.choice(["", "", "", "(s32)", "(M2C_UNK)"])
    word = rng.choice(["M2C_UNK *", "M2C_UNK *", "s32 *", "u32 *"])
    return f"    {dest} = {cast}M2C_UNALIGNED32(M2C_FIELD({base}, {word}, {off}));\n"


def args(rng):
    n = rng.choice([1, 2, 2, 3, 4, 5])
    base = rng.choice(["&D_80001000", "ptr", "& D_80001000", "&D_80001000"])
    first = rng.choice([0x18, 0x18, 0x118, 0x1C, 0xFFC])
    off0 = rng.choice([0, 0, 0, 8, 12, 0x10])
    hexoff = rng.random() < .5
    f = (lambda v: hex(v).upper().replace("0X", "0x")) if hexoff else str
    names = [f"sp{first + 4 * i:X}" for i in range(n)]
    decls = "".join(f"    {rng.choice(['M2C_UNK', 'M2C_UNK', 's32', 'u32'])} {d};\n" for d in names if rng.random() < .96)
    body = ""
    for i, d in enumerate(names):
        off = off0 + 4 * i
        if rng.random() < .05:
            off += 4
        b = base if rng.random() < .95 else "other"
        body += copy(rng, d, b, f(off) if rng.random() < .93 else rng.choice(["010", "00", "0x0"]))
        if rng.random() < .04:
            body += "    x = 1;\n"
    k = rng.random()
    uses = rng.choice([f"find(&{names[0]});", f"find(&{names[0]}, &{names[-1]});", f"find(&{names[-1]});", f"find({names[0]});",
                       f"find(x && &{names[0]});", f"find(&{names[0]});"])
    if k < .1 and n > 1:
        uses = f"clear({names[1]});"
    if k > .95:
        names2 = names[0]
        decls += f"    s32 {names2};\n"
    src = rng.choice(["", "extern M2C_UNK D_80001000;\n"]) + "s32 check(void)\n{\n" + decls + "\n" + body + f"    {uses}\n    return 0;\n}}\n"
    if rng.random() < .05:
        src = "typedef struct { char data[16]; } __repair_bytes16;\n" + src
    return [src, rng.choice(["check"] * 15 + ["nope"])]


FUNCTIONS = {"unaligned_stack_struct_copy.variants": args}
