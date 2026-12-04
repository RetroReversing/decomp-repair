"""Generators for frame_gap_scaffold (tests/module_diff.py): `addiu $sp` rows whose only differences are stack offsets, in functions with leading declarations."""

DECLS = ["    f32 v[4];", "    char text[0x10];", "    s32 i;", "    u8 *p = 0;", "    struct S s;", "    s32 a, b;", "    int q[2];"]
SIZES = ["0x58", "0x38", "0x40", "88", "56", "0x3C", "0x440", "0x10", "0x18", "0x20", "0058", "0x"]


def frame_rows(rng):
    t, c = rng.choice(SIZES), rng.choice(SIZES)
    if rng.random() < .6:
        t, c = "0x58", rng.choice(["0x38", "0x30", "0x50", "0x18"])
    rows = [(rng.choice(" ss s r"[:2] + "s"), f"addiu $sp, $sp, -{t}", f"addiu $sp, $sp, -{c}")]
    if rng.random() < .15:
        rows[0] = (rows[0][0], rows[0][1], "nop")
    for _ in range(rng.randint(0, 2)):
        rows.append((rng.choice([" ", "s", "s", "s", "r"]), rng.choice(["sw $ra, 0x2c($sp)", "nop", "", "addiu $sp, $sp, -0x8"]), "sw $ra, 0x1c($sp)"))
    rng.shuffle(rows)
    return [list(r) for r in rows]


def src(rng, name):
    decls = "\n".join(rng.sample(DECLS, rng.randint(0, 6)))
    pad = "    s32 frame_pad;\n" if rng.random() < .1 else ""
    ind = rng.choice(["", "", "\t"])
    body = ["    g(text, v);", "    for (i = 0; i < n; i++) {", "        v[0] += 1.0f;", "    }", "    return i;"]
    text = f"void g(char *, f32 *);\ns32 {name}(s32 n) {{\n{pad}{decls}\n\n" + "\n".join(body[: rng.randint(0, 5)]) + "\n}\n"
    return text.replace("    ", ind) if ind else text


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [src(rng, name), name if rng.random() < .95 else "g", frame_rows(rng)]


def gap_args(rng):
    return [frame_rows(rng) if rng.random() < .97 else []]


FUNCTIONS = {"frame_gap_scaffold.from_rows": args, "frame_gap_scaffold.gap": gap_args}
