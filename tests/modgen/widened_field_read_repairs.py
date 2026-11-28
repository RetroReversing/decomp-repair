"""Generators for widened_field_read_repairs (tests/module_diff.py): `(s32) M2C_FIELD(rec, u16 *, off)` reads followed by a compare or mask."""

CASTS = ["(s32)", "(u32)", "(int)", "(unsigned int)", "( s32 )", "(unsigned  int)", "(s16)", "(u8)"]
TYPES = ["u16 *", "s16 *", "u16*", " s16  * ", "u32 *", "u8 *", "s16"]
AFTERS = [" == 0", " != 0", " <= 3", " >= 1", " < 2", " > 2", " & 0xFF", " | 1", " && 1", " || 0", ";", " + 1", "  \t  == 0", "                  == 0"]
BASES = ["rec", "s2", "arg0->next", "f(a, b)", "a[1, 2]", "(p + 1)", "x"]


def read(rng):
    base = rng.choice(BASES)
    off = rng.choice(["-0x10", "-0xC", "4", "0x1A", "(x, 4)", "[1,2]"])
    return f"{rng.choice(CASTS)} M2C_FIELD({base}, {rng.choice(TYPES)}, {off}){rng.choice(AFTERS)}"


def args(rng):
    stmts = "\n    ".join(f"if ({read(rng)}) {{ y = 1; }}" for _ in range(rng.randint(1, 10)))
    if rng.random() < .1:
        stmts = stmts.replace("M2C_FIELD(", "M2C_FIELD (", 1)
    if rng.random() < .1:
        stmts = stmts.replace("if (", "/* (s32) M2C_FIELD(a, u16 *, 2) == 0 */ if (", 1)
    src = "void f(void) {\n    " + stmts + "\n}\n"
    return [src, rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"widened_field_read_repairs.variants": args}
