"""Generators for field_copy_to_head (tests/module_diff.py): runs of simple statements with one field copy near the end."""
CONST = ["M2C_FIELD(q, u8 *, 0x10) = 0;", "M2C_FIELD(q, u16 *, 0x12) = 1;", "M2C_FIELD(q, s32 *, 0x20) = 5;", "x = 1;", "y = 2;", "z = x;",
         "M2C_FIELD(q, u8 *, 0x30) = 7;", "phase = 1.5f;", "M2C_FIELD(q, u32 *, 0x40) = 0x80;"]
CLASH = ["f(x);", "M2C_FIELD(q, u8 *, 0x34) = 2;", "M2C_FIELD(p, u8 *, 0x34) = 2;", "x = M2C_FIELD(p, s32 *, 0x34);", "q->a = 1;", "D_80001000 = 1;"]


def copy(rng):
    ty = rng.choice(["u8", "u16", "s32", "u32", "f32"])
    off = rng.choice(["0x34", "0x34", "52", "0x4", "010", "0X34"])
    to_off = off if rng.random() < .9 else rng.choice(["0x38", "0x35"])
    cast = rng.choice(["", "", "", "(s32) ", "(u8) ", "(foo *) ", "((s16))"])
    src_ty = rng.choice([ty, ty, "s32", "u16"])
    base = rng.choice(["p", "p", "q", "r"])
    form = rng.choice(["M2C_FIELD(q, {t} *, {to}) = {c}M2C_FIELD({b}, {s} *, {o});", "M2C_FIELD(q, {t} *, {to}) = {c}M2C_FIELD({b}, {s} *, {o}) + 1;",
                       "M2C_FIELD(q, {t} *, {to}) = {c}M2C_FIELD({b}, {s} *, {o});"])
    return form.format(t=ty, to=to_off, c=cast, b=base, s=src_ty, o=off)


def source(rng, name):
    n = rng.randint(7, 14)
    stmts = [rng.choice(CONST if rng.random() < .85 else CLASH) for _ in range(n)]
    stmts.insert(rng.randint(5, n), copy(rng))
    if rng.random() < .3:
        stmts.insert(rng.randint(5, len(stmts)), copy(rng))
    sep = rng.choice(["\n    ", "\n    ", "\n    if (a) {\n    }\n    "])
    cut = rng.randint(0, len(stmts))
    body = "    " + "\n    ".join(stmts[:cut]) + (sep if rng.random() < .3 else "\n    ") + "\n    ".join(stmts[cut:])
    decls = "    s32 x;\n    s32 y;\n    s32 z;\n    f32 phase;\n"
    return f"void {name}(u8 *p, u8 *q, s32 a) {{\n{decls}{body}\n}}\n"


def args(rng):
    return [source(rng, "f"), rng.choice(["f"] * 19 + ["g"])]


FUNCTIONS = {"field_copy_to_head.variants": args}
