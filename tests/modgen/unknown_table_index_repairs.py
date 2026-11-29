"""Generators for unknown_table_index_repairs (tests/module_diff.py): `*(t + &D)` reads with `t = i * 2` and halfword `%lo` accesses."""


def source(rng, name):
    sym = rng.choice(["D_80001000", "D_80002000", "tbl"])
    syms = [sym] + ([rng.choice(["D_80003000", "tbl2"])] if rng.random() < .4 else [])
    k = rng.choice([2, 2, 4, 1, 3])
    t = rng.choice(["t", "off"])
    ty = rng.choice(["u16", "s32", "u8", "int"])
    decls = "".join(f"extern {rng.choice(['M2C_UNK'] * 6 + ['s32', 'extern M2C_UNK'])} {s};\n" for s in syms)
    uses = []
    for s in syms:
        form = rng.choice([f"*({t} + &{s}) = 0;", f"*( &{s} + {t} ) = 1;", f"x = *({t} + &{s});", f"*({t}+&{s}) = x;", f"*({s} + {t}) = 2;", f"*(u + &{s}) = 3;"])
        uses.append(form)
    assign = rng.choice([f"{t} = i * {k};", f"{t} = (i + 1) * {k};", f"{t} = i*{k} ;", f"{t} += 2;", f"{t} = i * {k};"])
    extra = rng.choice(["", "", f"    y = {t};\n", f"    {t} = 0;\n"])
    decl_t = rng.choice([f"    {ty} {t};\n", f"    {ty} {t};\n", f"    {ty} {t} ;\n"])
    u = rng.choice(["", "    s32 u;\n"])
    body = "        " + assign + "\n        " + "\n        ".join(uses) + "\n"
    return (decls + f"void {name}(s32 n) {{\n{decl_t}    s32 i;\n    s32 x;\n    s32 y;\n{u}    for (i = 0; i < n; i++) {{\n{body}    }}\n{extra}}}\n"), syms


def asm_for(rng, syms):
    lines = []
    for s in syms:
        for _ in range(rng.choice([0, 1, 1, 2])):
            op = rng.choice(["sh", "sh", "lhu", "lh", "sw", "lw", "sb", "lbu", "lwc1", "swc1", "ldc1"] if rng.random() < .3 else ["sh", "lhu", "sw", "sb", "lbu"])
            lines.append(f"{op} $zero, %lo({s})($v1)")
    if rng.random() < .1:
        lines = ["nop"]
    return "\n".join(lines)


def args(rng):
    src, syms = source(rng, "f")
    asm = asm_for(rng, syms)
    return [src, rng.choice(["f"] * 19 + ["g"]), asm if rng.random() < .95 else ""]


FUNCTIONS = {"unknown_table_index_repairs.variants": args}
