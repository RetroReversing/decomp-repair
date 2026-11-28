"""Generators for constant_store_unsigned: signed narrow stores of constants the assembly materialises in the unsigned range."""
from . import common

KINDS = ["s8", "s16", "signed char", "short", "signed  short", "u8", "s32"]
VALUES = ["0xC8", "200", "0xC800", "51200", "0x7F", "0x80", "0xFF", "0x100", "0x8000", "0xFFFF", "0x10000", "0", "128"]


def asm(rng, vals):
    lines = []
    for v in vals:
        lines.append(rng.choice([f"addiu $v0, $zero, {v}", f"li $v0, {v}", f"ori $a0, $zero, {v}", f"ori $t0, $t1, {v}", f"addiu $v0, $0, {v}"]))
    return "\n".join(lines + ([common.c_text(rng, 3)] if rng.random() < .1 else []))


def generate(rng):
    vals = [rng.choice(VALUES[:9]) for _ in range(rng.randint(1, 3))]
    members = [rng.choice(["flag", "mode", "x", "pad"]) for _ in range(3)]
    decl = []
    for _ in range(rng.randint(1, 3)):
        ms = rng.sample(members, rng.randint(1, 3))
        ms = [m + rng.choice(["", "", "[4]"]) for m in ms]
        decl.append(f"    {rng.choice(KINDS)} {', '.join(ms)};")
    struct = rng.choice(["struct S", "union U", "struct"]) + " {\n" + "\n".join(decl) + "\n" + rng.choice(["", "    struct { s8 a; } in;\n"]) + "} ;\n"
    stmts = []
    for _ in range(rng.randint(1, 5)):
        t = rng.choice(KINDS[:5] * 3 + KINDS[5:])
        wide = t in ("s16", "short", "signed  short")
        v = rng.choice(([x for x in vals if (int(x, 0) > 0xFF) == wide] or vals) * 4 + VALUES)
        stmts.append(rng.choice([
            f"M2C_FIELD(p, {t} *, 0x17) = {v};", f"M2C_FIELD(p, {t} *, -4) = {v};", f"M2C_FIELD(p, {t} *, 0x17) == {v};",
            f"*({t} *)(p + 4) = {v};", f"*(({t} *) p) = {v};", f"*({t} *)p += {v};",
            f"p->{rng.choice(members)} = {v};", f"p.{rng.choice(members)}[2] = {v};", f"p->{rng.choice(members)} += {v};",
            f"x = {v};", "M2C_FIELD(p, s8 * 0x17) = 0xC8;", f"M2C_FIELD(q(1), s8 *, 3) = {v}", common.c_text(rng, 3)]))
    src = (struct if rng.random() < .7 else "") + "void f(struct S *p) {\n    " + "\n    ".join(stmts) + "\n}\n"
    if rng.random() < .1:
        src = src.replace("0x", "0", 1)
    return [src, rng.choice(["f"] * 9 + ["g"]), asm(rng, vals) if rng.random() < .93 else ""]


FUNCTIONS = {"constant_store_unsigned.variants": generate}
