"""Generators for address_store_value_read (tests/module_diff.py): stores of `&global` with the global's extern declared (or not) in the source or header."""

SYMS = ["D_800B2FE0", "gHead", "D_80001000", "sym"]
TYPES = ["s32", "u32", "int", "unsigned int", "M2C_UNK", "M2C_UNK32", "u8", "s16", "f32", "s32 *", "unsigned  int"]


def statement(rng, sym):
    lv = rng.choice(["*(s32 *)(D_802028E0 + off)", "p->next", "x", "a[1]", "*q"])
    rhs = rng.choice([f"&{sym}", f"(s32)&{sym}", f"( u32 ) & {sym}", f"(M2C_UNK)&{sym}", f"(u8)&{sym}", f"&{sym}"])
    op = rng.choice(["="] * 10 + ["==", "+=", "!=", "<=", "-="])
    if rng.random() < .1:
        return f"s32 t = &{sym};"
    if rng.random() < .05:
        return f"{sym} = &{sym};"
    return f"{lv} {op} {rhs};"


def source(rng, syms):
    ext = "".join(f"extern {rng.choice(TYPES[:5] if rng.random() < .85 else TYPES)} {s}{rng.choice(['', '', '[]', '[4]'])};\n" for s in syms if rng.random() < .8)
    body = "\n    ".join(statement(rng, rng.choice(syms)) for _ in range(rng.randint(1, 5)))
    return ext + rng.choice(["void f(void) {\n    ", "void f(int off) {\n  "]) + body + "\n}" + rng.choice(["", "\n"])


def args(rng):
    syms = rng.sample(SYMS, rng.randint(1, 3))
    header = rng.choice(["", "", "", "".join(f"extern s32 {s};\n" for s in syms), f"extern u8 {syms[0]};"])
    return [source(rng, syms), rng.choice(["f"] * 9 + ["g"]), header]


FUNCTIONS = {"address_store_value_read.variants": args}
