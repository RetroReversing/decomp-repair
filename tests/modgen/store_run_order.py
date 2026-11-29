"""Generators for store_run_order (tests/module_diff.py): runs of stores through one base pointer in the spellings the module reads
(`M2C_FIELD`, a cast byte offset, a one-member record, `->member`, `base[i]`, a local struct's members, plain locals and scalar
globals), mixed with barriers (calls, global reads, a branch) and a constant stored more than once."""

OFFS = ["0", "4", "8", "0xC", "0x10", "0x64", "0x98"]
CONSTS = ["0xC8", "200", "1", "0x117", "0", "-3", "7"]
TYPES = ["s32", "s32", "s16", "u8", "M2C_UNK", "f32"]


def stmt(rng, base, locals_, structs):
    r = rng.random()
    off = rng.choice(OFFS)
    val = rng.choice(CONSTS)
    t = rng.choice(TYPES)
    if r < .3:
        return f"M2C_FIELD({base}, {t} *, {off}) = {val};"
    if r < .38:
        return f"M2C_FIELD({base}, M2C_UNK **, {rng.choice(OFFS)}) = &func_8002F8D0;"
    if r < .46:
        return f"(((Field_s32 *) (((char *) {base}) + {off}))->v) = {val};"
    if r < .52:
        return f"*(s32 *)((char *){base} + {off}) = {rng.choice(locals_)};"
    if r < .56:
        return f"{base}->{rng.choice(['a', 'b', 'c'])} = {val};"
    if r < .6:
        return f"{base}[{rng.randint(0, 3)}] = {val};"
    if r < .66:
        return f"{rng.choice(locals_)} = M2C_FIELD({base}, s32 *, {off});"
    if r < .7:
        return f"{rng.choice(locals_)} += {rng.randint(1, 5)};"
    if r < .74:
        return f"{rng.choice(locals_)} = {rng.choice(locals_)} / 3;"
    if r < .78:
        return f"G{rng.randint(0, 2)} = {val};"
    if r < .8:
        return f"G{rng.randint(0, 2)} &= ~1;"
    if r < .84 and structs:
        return f"{rng.choice(structs)}.{rng.choice(['pri', 'bus', 'pitch'])} = {rng.choice(['0', 'q', '(s16) M2C_FIELD(arg0, const s32 *, 0xC)'])};"
    if r < .87:
        return f"M2C_FIELD(arg0, s32 *, {off}) = {val};"
    if r < .9:
        return f"g({rng.randint(0, 9)});"
    if r < .92:
        return f"{rng.choice(locals_)} = D_800BD170;"
    if r < .94:
        return f"{rng.choice(locals_)} = g(5);"
    if r < .95:
        return "case 1:"
    if r < .96:
        return "if (q) { r = 2; }"
    return f"M2C_FIELD({base}, s32 *, {off}) = (s32) D_800BD170;"


def variants(rng):
    base = rng.choice(["p", "p", "obj"])
    locals_ = ["q", "r"]
    struct = rng.random() < .35
    structs = ["cfg"] if struct else []
    body = "".join(f"    {stmt(rng, base, locals_, structs)}\n" for _ in range(rng.randint(2, 9)))
    if rng.random() < .3:
        body += f"    M2C_FIELD({base}, s32 *, {rng.choice(OFFS)}) = {rng.choice(CONSTS)};\n"
    sdecl = "    struct {\n        s16 pri;\n        s16 bus;\n        s8 pitch;\n    } cfg;\n" if struct else ""
    if struct and rng.random() < .15:
        sdecl = sdecl.replace("struct", "union")
    word = rng.choice([""] * 25 + ["volatile ", "goto "]) 
    src = (f"s32 f(void *arg0) {{\n    void *{base};\n    s32 q;\n    s32 r;\n{sdecl}    {base} = alloc(1, 2);\n"
           f"{body}    g({base});\n    {word}return (s32) {base};\n}}\n")
    if word == "goto ":
        src = src.replace("goto return", "goto L;")
    ext = rng.choice(["extern s32 G0;\nextern s32 G1;\nextern u8 G2;\n", "extern s32 G0;\nextern volatile s32 G1;\n", ""])
    src = ext + src
    header = rng.choice(["", "", "typedef struct { s32 v; } Field_s32;\n"])
    if rng.random() < .15:
        src = "typedef struct { s32 v; } Field_s32;\n" + src
    elif header:
        pass
    name = rng.choice(["f"] * 30 + ["nope"])
    return [src, name, header]


FUNCTIONS = {"store_run_order.variants": variants}
