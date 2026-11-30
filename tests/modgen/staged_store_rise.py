"""Generators for staged_store_rise (tests/module_diff.py): the module's own test shape (runs of constant stores through a
pointer, then a store of `other->field + k`), with offsets spelled as M2C_FIELD, `*(T *)(p + n)` or members, blocks
repeated, and blockers (calls, other-pointer stores, nested blocks, volatile) mixed in."""

HEADER = "typedef unsigned char u8;\ntypedef unsigned short u16;\ntypedef int s32;\n"
STRUCT = "typedef struct E { s32 owner; u16 index; u8 kind; u8 state; struct E *link; } E;\n"
MEMBERS = [("owner", "s32"), ("index", "u16"), ("kind", "u8"), ("state", "u8")]


def block(rng, dst, src, indent):
    lines = []
    for _ in range(rng.randint(1, 4)):
        r = rng.random()
        m = rng.choice(["owner", "kind", "state", "index", "link"])
        if r < .55:
            lines.append(f"{dst}->{m} = {rng.choice(['2', '3', '0', 'self'])};")
        elif r < .7:
            lines.append(f"{dst}->{m} = {src}->{rng.choice(['owner', 'index', 'kind'])};")
        elif r < .78:
            lines.append(f"{rng.choice(['tmp', 'cnt', 'self'])}{'->kind' if rng.random() < .3 else ''} = {rng.choice(['1', 'cnt'])};")
        elif r < .84:
            lines.append(rng.choice(["alloc();", "other->kind = 1;", "{ cnt = 2; }", "lbl: cnt = 1;", "foo(self);", "*(u8 *)((u8 *)child + 4) = 1;"]))
        elif r < .9:
            lines.append(f"M2C_FIELD({dst}, u8 *, {rng.choice([4, 6, 8])}) = {rng.choice(['1', '2'])};")
        else:
            lines.append(f"cnt = {src}->index + 1;")
    k = rng.choice(["", " + 2", " + 1", " - 1", " + 0x10"])
    m = rng.choice(["index", "index", "owner", "kind"])
    sm = rng.choice(["index", "index", "owner", "state"])
    r = rng.random()
    if r < .75:
        lines.append(f"{dst}->{m} = {src}->{sm}{k};")
    elif r < .85:
        lines.append(f"{dst}->{m} = ({rng.choice(['u16', 's32'])}){src}->{sm}{k};")
    elif r < .92:
        lines.append(f"{dst}->{m} = {src}->{sm} + {src}->owner;")
    else:
        lines.append(f"{dst}->{m} = {rng.choice(['a', 'cnt'])} + 2;")
    if rng.random() < .4:
        lines.append(f"{dst}->link = self;")
    return "\n".join(indent + line for line in lines)


def args(rng):
    blocks = []
    for _ in range(rng.choice([1, 2, 2, 3])):
        src = rng.choice(["self", "self", "other"])
        inner = block(rng, "child", src, "        ")
        blocks.append(f"    child = alloc();\n    if (child != 0) {{\n{inner}\n    }}")
    decl = "    E *child;\n    E *other;\n    s32 cnt;\n    s32 tmp;\n" + ("    volatile s32 vv;\n" if rng.random() < .05 else "")
    body = "\n".join(blocks)
    if rng.random() < .1:
        body = body.replace("{\n", "{ ", 1)
    st = STRUCT if rng.random() < .93 else ""
    src = f"{st}E *alloc(void);\nvoid f(E *self, s32 a) {{\n{decl}\n{body}\n}}\n"
    name = "f" if rng.random() < .96 else "g"
    return [src, name] + ([HEADER] if rng.random() < .9 else [])


FUNCTIONS = {"staged_store_rise.variants": args}
