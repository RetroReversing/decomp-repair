"""Generators for word_table_pointer_sum (tests/module_diff.py): m2c's `*((i * 4) + base)` over an unknown word table and the loads that give its width."""

OFFSETS = ["(index * 4)", "(((index * 4) | 2))", "((index * 4) + 2)", "(index << 2)", "((index << 2) | 1)", "((i + 1) * 8)", "(index * 3)", "(index * 4) | 6",
           "(index)", "(0x10 * 4)", "(index * 08)", "(index << 40)", "((index + 1) << 1)"]
LOADS = ["lhu", "lh", "lbu", "lb", "lw"]


def asm(rng, sym):
    if rng.random() < .1:
        return ""
    reg = rng.choice(["$s6", "$a1", "$t3"])
    lines = [f"lui $v0, %hi({sym})", f"addiu {reg}, $v0, %lo({sym})"]
    for _ in range(rng.randint(1, 3)):
        lines += ["sll $v0, $s0, 2", f"addu $v0, $v0, {reg}", f"{rng.choice(LOADS[:3] if rng.random() < .8 else LOADS)} $v1, 0x0($v0)"]
    if rng.random() < .2:
        lines.append(f"lhu $v1, %lo({sym})($a0)")
    return "\n".join(lines) + "\n"


def args(rng):
    sym = rng.choice(["D_80100000", "D_80100008"])
    name = rng.choice(["spawn"] * 9 + ["Foo::bar"])
    via = rng.choice(["table", "&" + sym, "table"])
    stmts = []
    if via == "table" or rng.random() < .3:
        stmts.append(f"table = &{sym};")
    if rng.random() < .15:
        stmts.append("table = 0;")
    for k in range(rng.randint(1, 3)):
        off = rng.choice(OFFSETS)
        pair = f"{off} + {via}" if rng.random() < .6 else f"{via} + {off}"
        read = rng.choice([f"*({pair})", f"*({pair}) >> 1", f"*(({pair}))", f"*({pair}) = 3", f"*({pair})++", f"*({pair})[0]"])
        stmts.append(rng.choice([f"out[{k}] = (s16) ({read});", f"x = {read};", f"return {read};", f"{read};"]))
    if rng.random() < .2:
        stmts.append(rng.choice(["keep(table);", f"keep(&{sym});", "g(*table);"]))
    decl = f"extern {rng.choice(['M2C_UNK', 's32', 'u32', 'int', 'u8'])} {sym};\n"
    if rng.random() < .2:
        decl += "extern M2C_UNK D_80100008;\n"
    ptr = "    M2C_UNK *table;\n" if rng.random() < .9 else "    s32 *table;\n"
    body = "".join(f"    {s}\n" for s in stmts)
    src = f"{decl}\nvoid {name}(s16 *out, s32 index)\n{{\n{ptr}\n{body}}}\n"
    return [src, name if rng.random() < .95 else "other", asm(rng, sym)]


FUNCTIONS = {"word_table_pointer_sum.variants": args}
