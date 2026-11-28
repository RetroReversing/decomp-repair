"""Generators for call_table_stage (tests/module_diff.py): calls that index one extern table twice, with a narrow index load."""

TABLES = ["tab", "links", "gTable", "ents"]
KINDS = ["s32", "u8", "struct Foo *", "volatile s32", "unsigned  short", "void *", "s16"]


def arg(rng, tables):
    t = rng.choice(tables)
    return rng.choice([
        f"{t}[words[k].link]", f"{t}[*(s8 *)(rec + 0x182)]", f"{t}[*(u16 *)(rec + 4)]", f"{t}[*((s8 *)p)]", f"{t}[x]", f"{t}[ *(s16 *)(a + (b)) ]",
        f"{t}[*(s8 *)(rec + f(1))]", f"{t}[*(s32 *)(rec + 8)]", "a", "0", "x + 1", "next()", "y = 2", "y++", f"{t}[*(s8 *)(rec + (1)]", f"{t}[i][j]",
    ])


def args(rng):
    tables = rng.sample(TABLES, rng.randint(1, 2))
    ext = header = ""
    for t in tables:
        d = f"extern {rng.choice(KINDS[:3] * 3 + KINDS)} {t}[{rng.choice(['', '4', '0x10'])}];\n"
        if rng.random() < .3:
            header += d
        elif rng.random() < .95:
            ext += d
    body = []
    for _ in range(rng.randint(1, 5)):
        callee = rng.choice(["unlink", "unlink", "go", "if", "sizeof"])
        c = f"{callee}({', '.join(arg(rng, tables) for _ in range(rng.randint(1, 4)))});"
        k = rng.random()
        if k < .2:
            c = "{ " + c + " }"
        elif k < .3:
            c = "y = " + c
        elif k < .4:
            c = "if (mode != 0)\n  {\n    " + c + "\n  }"
        elif k < .45:
            c = "x = 1; " + c
        body.append("  " + c)
    local = rng.choice(["", "", "  s32 unlink_index_stage;\n", "  s32 y;\n", "  int tab_base;\n", "  int links_base;\n"])
    src = ext + "void handler(char *rec, s32 mode)\n{\n" + local + "\n".join(body) + "\n}\n"
    return [src, rng.choice(["handler"] * 15 + ["nope"]), header]


FUNCTIONS = {"call_table_stage.variants": args}
