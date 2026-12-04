"""Generators for guard_loop_table_pointer (tests/module_diff.py): a table read in a loop inside a guard."""


def args(rng):
    tbl = rng.choice(["D_800AA1BC", "tab", "T"])
    ty = rng.choice(["Vec3i", "s32", "struct Foo", "return", "u8"])
    ext = f"extern {ty} {tbl}[];\n"
    other = "extern s32 D_80107040;\n"
    decls = ["    s32 i;", "    s32 j = 0;", "    u8 *p;", "    volatile s32 v;" if rng.random() < .08 else "    s32 k;"]
    rng.shuffle(decls)
    decls = decls[:rng.randint(0, 3)]
    loop_kw = rng.choice(["for (i = 0; i < 4; i++)", "while (i < 4)", "for (;;)"])
    reads = [rng.choice([f"{tbl}[i].x", f"{tbl}[j]", f"{tbl}[i + 1].z", "a[i]", f"x{tbl}[i]", f"{tbl}.y"]) for _ in range(rng.randint(1, 3))]
    inner = [f"            a[i] = {r};" for r in reads]
    guard = ["    if (D_80107040 & 0x4000) {"] + (["        s32 q;"] if rng.random() < .4 else []) + (["        s32 w = 1;"] if rng.random() < .3 else [])
    loop = [f"        {loop_kw} {{"] + inner + ["        }"]
    if rng.random() < .15:
        loop = loop[:1] + ["        do {", "            a[0] = %s[i];" % tbl, "        } while (0);"] + loop[1:]
    tail = ["    }"]
    if rng.random() < .3:
        tail = ["    } else {", f"        {loop_kw} {{", f"            a[i] = {tbl}[i];", "        }", "    }"]
    lines = ["s32 f(Obj *o, Rec *p, s32 *a)", "{"] + decls + guard + loop + tail + ["    return a[0];", "}"]
    if rng.random() < .15:
        lines = lines[:2] + ["    if (a) {"] + ["    " + l for l in lines[2:-2]] + ["    }"] + lines[-2:]
    src = ("" if rng.random() < .5 else ext + other) + "\n".join(lines) + "\n"
    header = ext if src.find(ext) < 0 else ("" if rng.random() < .8 else other)
    return [src, rng.choice(["f"] * 30 + ["g"]), header]


FUNCTIONS = {"guard_loop_table_pointer.variants": args}
