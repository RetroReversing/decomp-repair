"""Generators for store_adjacent_gather (tests/module_diff.py): a spawner storing fields of a record taken from a call, with
the record laid out in a `struct` of the source or the header (members by name) or addressed by M2C_FIELD offsets."""
CONSTS = ["0x64", "0", "1", "-2", "0xC8"]
MEMBER_SETS = [
    "    s32 id;\n    f32 x;\n    f32 y;\n    f32 z;\n    s32 f10;\n    s32 f14;\n    void *f18;\n",
    "    s32 id;\n    s16 a;\n    s16 b;\n    u8 c;\n    u8 d;\n    s32 e[3];\n    s32 (*fn)(s32);\n    f32 x;\n    f32 y;\n    f32 z;\n    s32 f10;\n    s32 f14;\n    void *f18;\n",
    "    s32 id;\n    f32 x;\n    f32 y;\n    f32 z;\n    s32 e[010];\n    s32 f10;\n    s32 f14;\n    void *f18;\n",
    "    s32 id;\n    f32 x;\n    f32 y;\n    f32 z;\n    struct Other o;\n    s32 f10;\n    s32 f14;\n    void *f18;\n",
    "    int id;\n    float x;\n    float y;\n    float z;\n    unsigned f10;\n    char f14;\n    double f18;\n",
]
FIELDS = ["id", "x", "y", "z", "f10", "f14", "f18", "a", "b", "e", "fn"]


def stmt(rng, o):
    r = rng.random()
    if r < .5:
        return f"{o}->{rng.choice(FIELDS)} = {rng.choice(['a->x + (f32) d[0]', rng.choice(CONSTS), 'a->y', '&spawn', 'q'])};"
    if r < .7:
        off = rng.choice(["0", "4", "8", "0xC", "0x10", "0x14", "0x18"])
        return f"M2C_FIELD({o}, {rng.choice(['f32', 's32', 's16'])} *, {off}) = {rng.choice(['n', rng.choice(CONSTS)])};"
    if r < .78:
        return f"M2C_FIELD({o}, s32 *, {rng.choice(['0', '4', '8', '0xC'])}) = M2C_FIELD(a, s32 *, 4);"
    if r < .84:
        return f"{o}[{rng.randint(0, 3)}] = {rng.choice(CONSTS)};"
    if r < .9:
        return f"{rng.choice(['q', 'r'])} = {rng.choice(CONSTS)};"
    if r < .95:
        return f"g({rng.randint(0, 3)});"
    return f"{o}->{rng.choice(FIELDS)} = {o}->{rng.choice(FIELDS)};"


def args(rng):
    tag = rng.choice(["Obj", "Obj", "Foo"])
    members = rng.choice(MEMBER_SETS[:2] * 4 + MEMBER_SETS[2:])
    struct = f"typedef struct {tag} {{\n{members}}} {tag};\n"
    if rng.random() < .15:
        struct = f"/* struct x {{ s32 y; }} */\nstruct {tag} {{\n{members}}};\n"
    where_header = rng.random() < .3
    o = "o"
    ptype = rng.choice([f"{tag} *"] * 5 + [f"struct {tag} *", "void *"])
    body = [stmt(rng, o) for _ in range(rng.randint(2, 8))]
    if rng.random() < .7:  # a position group stored out of order around constants
        fields = ["x", "y", "z", "f10", "f14", "f18"]
        picked = rng.sample(fields, rng.randint(3, 6))
        body = [f"{o}->{f} = {rng.choice(['a->x + (f32) d[0]', rng.choice(CONSTS), 'a->y'])};" for f in picked]
        if rng.random() < .3:
            body.insert(rng.randint(0, len(body)), stmt(rng, o))
    call = rng.choice([f"{o} = spawn(a, d);"] * 6 + [f"{o} = a;", f"{o} = (void *) spawn(a, d);"])
    word = rng.choice([""] * 20 + ["volatile "])
    name = rng.choice(["func_spawn"] * 9 + ["other"])
    src = ("" if where_header else struct) + (f"void *spawn(Obj *a, s32 d[3]);\n") + (
        f"void *func_spawn({ptype}a, s32 *d) {{\n    {ptype}{o};\n    s32 q;\n    s32 r;\n    s32 n;\n\n    {call}\n"
        + "".join(f"    {b}\n" for b in body) + f"    {word}return {o};\n}}\n")
    return [src, name, struct if where_header else ""]


FUNCTIONS = {"store_adjacent_gather.variants": args}
