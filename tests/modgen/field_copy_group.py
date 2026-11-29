"""Generators for field_copy_group (tests/module_diff.py): a spawner that takes a record from an allocation call, copies fields
from a parent and stores constants, in the spellings the module reads."""
CONSTS = ["0xC8", "200", "1", "0x117", "0", "-3", "7"]
OFFS = ["0", "4", "8", "0xC", "0x10", "0x14", "0x18"]


def stmt(rng, o, parent):
    r = rng.random()
    off = rng.choice(OFFS)
    t = rng.choice(["s32", "s32", "s16", "f32"])
    if r < .3:
        return f"M2C_FIELD({o}, {t} *, {off}) = M2C_FIELD({parent}, {t} *, {off});"
    if r < .4:
        return f"M2C_FIELD({o}, {t} *, {off}) = M2C_FIELD({parent}, {rng.choice(['s32', 's16'])} *, {rng.choice(OFFS)});"
    if r < .6:
        return f"M2C_FIELD({o}, {t} *, {off}) = {rng.choice(CONSTS)};"
    if r < .66:
        return f"{o}->{rng.choice('xyz')} = {parent}->{rng.choice('xyz')};"
    if r < .72:
        return f"{o}->{rng.choice('xyz')} = {rng.choice(CONSTS)};"
    if r < .76:
        return f"M2C_FIELD({o}, s32 *, {off}) = M2C_FIELD({o}, s32 *, {rng.choice(OFFS)});"
    if r < .8:
        return f"M2C_FIELD({o}, s32 *, {off}) = M2C_FIELD(q, s32 *, {off});"
    if r < .84:
        return f"M2C_FIELD({o}, s32 *, {off}) = -{rng.choice(CONSTS[:3])};"
    if r < .88:
        return f"{o}[{rng.randint(0, 3)}] = {parent}[{rng.randint(0, 3)}];"
    if r < .92:
        return f"M2C_FIELD(p2, s32 *, {off}) = {rng.choice(CONSTS)};"
    if r < .95:
        return f"g({rng.randint(0, 3)});"
    return f"r = {rng.choice(CONSTS)};"


def source(rng, name):
    o = rng.choice(["o", "o", "obj"])
    second = rng.random() < .5
    assign = [f"{o} = alloc(1, 2);"]
    if second:
        assign = [f"tmp = alloc(3);", f"{o} = tmp;"] if rng.random() < .7 else [f"{o} = 0;", f"{o} = alloc(3);"]
    if rng.random() < .07:
        assign.append(f"{o} += 4;")
    body = [stmt(rng, o, "arg0") for _ in range(rng.randint(2, 9))]
    if second:
        body += [stmt(rng, "p2", "arg0") for _ in range(rng.randint(0, 3))]
    word = rng.choice([""] * 25 + ["volatile ", "goto "])
    src = (f"s32 {name}(void *arg0) {{\n    void *{o};\n    void *tmp;\n    void *p2;\n    void *q;\n    s32 r;\n"
           + "".join(f"    {a}\n" for a in assign) + "    p2 = alloc(5);\n" + "".join(f"    {l}\n" for l in body)
           + f"    g({o});\n    {word}return (s32) {o};\n}}\n")
    if word == "goto ":
        src = src.replace("goto return", "goto L;")
    return src


def args(rng):
    name = rng.choice(["f"] * 20 + ["spawn"])
    header = rng.choice(["", "", "typedef struct { s32 v; } Field_s32;\ntypedef struct { f32 v; } Field_f32;\n"])
    return [source(rng, name), name if rng.random() < .95 else "nope", header]


FUNCTIONS = {"field_copy_group.variants": args}
