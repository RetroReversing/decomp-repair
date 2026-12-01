"""Generators for inferred_layout_repairs (tests/module_diff.py): cast-and-byte-offset dereferences, M2C_FIELD macros and initialized local byte pointers."""

TYPES = ["int", "short", "char", "u8", "u16", "s32", "float", "f32", "unsigned int", "unsigned  short", "signed char", "void *", "double", "u32"]


def offset(rng):
    return rng.choice(["20", "24", "0x10", "014", "4", "8", "0", "30", "1100", "2", "12", "p2", "0x400"])


def access(rng, base, implicit):
    t = rng.choice(TYPES[:11] if rng.random() < .93 else TYPES)
    off = offset(rng)
    k = rng.random()
    if k < .25:
        return f"M2C_FIELD({base}, {t} *, {off})"
    inner = {0: f"({base}) + {off}", 1: f"(char *){base} + {off}", 2: f"(char *)({base}) + {off}", 3: f"(char*)((s32){base}) + {off}", 4: f"(u8 *)({base}) + {off}", 5: f"{base} + {off}"}[rng.randint(0, 5)]
    if implicit:
        inner = rng.choice([f"{base} + {off}", inner])
    wrap = rng.choice(["", "", "(", "(("])
    close = ")" * len(wrap)
    return f"*{wrap}({t} *)({inner}){close}"


def args(rng):
    base = rng.choice(["p", "q"])
    implicit = rng.random() < .35
    uses = ", ".join(access(rng, rng.choice([base] * 9 + ["r"]), implicit) for _ in range(rng.randint(1, 6)))
    stmts = "\n    ".join(f"use({access(rng, base, implicit)});" for _ in range(rng.randint(2, 5)))
    stmts += rng.choice(["", "", f"\n    {base}++;", f"\n    escape(&{base});", f"\n    use({base}[0]);", f"\n    {base} = other;"]) if implicit else ""
    if implicit:
        bt = rng.choice(["u8", "char", "s8", "unsigned char", "signed char", "u16", "const u8", "volatile u8"] if rng.random() < .15 else ["u8"])
        src = f"void f(void) {{\n    {bt} *{base} = global;\n    {stmts}\n}}\n"
    else:
        quals = rng.choice(["void *"] * 8 + ["volatile void *"])
        src = f"void f({quals}{base}, void *r) {{\n    {stmts}\n    use({uses});\n}}\n"
    if rng.random() < .05:
        src = "#define X 1\n" + src
    return [src, rng.choice(["f"] * 20 + ["g"]), rng.choice(["mips"] * 5 + ["ppc", "x86", "arm", "thumb", "mips64", "none"])]


FUNCTIONS = {"inferred_layout_repairs.variants": args}
