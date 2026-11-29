"""Generators for store_order_climb (tests/module_diff.py): long blocks of independent stores (8 and more lines) for `blocks` and `moves`.
`climb` takes the caller's scorer and is Rust-only."""
from decomprepair import store_order_climb as sc

CONSTS = ["0xC8", "200", "1", "0x117", "0", "-3", "7"]


def source(rng):
    n = rng.randint(2, 14)
    p = rng.choice(["p", "obj"])
    lines = []
    for k in range(n):
        r = rng.random()
        if r < .45:
            lines.append(f"M2C_FIELD({p}, s32 *, 0x{rng.choice([0, 4, 8, 12, 16, 20, 24, 28, 32, 36]):X}) = {rng.choice(CONSTS)};")
        elif r < .6:
            lines.append(f"{p}->{rng.choice('abcdef')} = {rng.choice(CONSTS)};")
        elif r < .7:
            lines.append(f"{rng.choice(['q', 'r'])} = {rng.choice(CONSTS)};")
        elif r < .8:
            lines.append(f"*(s32 *)((char *){p} + {rng.randint(0, 9) * 4}) = {rng.choice(['q', 'r', '5'])};")
        elif r < .87:
            lines.append(f"G{rng.randint(0, 2)} = {rng.choice(CONSTS)};")
        elif r < .93:
            lines.append(f"{p}[{rng.randint(0, 5)}] = {rng.choice(CONSTS)};")
        else:
            lines.append(rng.choice(["g(1);", "if (q) { r = 2; }", "q = D_800BD170;", "case 1:"]))
    word = rng.choice([""] * 30 + ["volatile ", "goto L; "])
    return (f"extern s32 G0;\nextern s32 G1;\nextern u8 G2;\ns32 f(void *arg0) {{\n    void *{p};\n    s32 q;\n    s32 r;\n    {p} = alloc(1, 2);\n"
            + "".join(f"    {l}\n" for l in lines) + f"    g({p});\n    {word}return (s32) {p};\n}}\n")


def args(rng):
    return [source(rng), rng.choice(["f"] * 30 + ["nope"]), rng.choice(["", "", "typedef struct { s32 v; } Field_s32;\n"]), rng.choice([8, 8, 8, 2, 4, 10])]


def blocks(source, name, header, minimum):
    return [[(s, e) for s, e, _ in g] for g in sc.blocks(source, name, header, minimum)]


FUNCTIONS = {"store_order_climb.blocks": args, "store_order_climb.moves": args}
WRAPPERS = {"store_order_climb.blocks": blocks}
