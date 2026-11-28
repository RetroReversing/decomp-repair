"""Generators for member_immediate_signedness (tests/module_diff.py): unsigned narrow struct members assigned a negative literal."""
from . import common

TYPES = ["u8", "u16", "unsigned char", "unsigned  short", "s16", "u32"]


def variants(rng):
    members = ["a", "b", "c", "d", "tab"]
    decls = []
    for _ in range(rng.randint(0, 3)):
        ty = rng.choice(TYPES)
        names = rng.sample(members, rng.randint(1, 3))
        names = [n + (rng.choice(["", "", "[4]", "[N]"])) for n in names]
        pad = rng.choice(["    ", "\t", "  "])
        decls.append(f"{pad}{ty} {', '.join(names)};")
        if rng.random() < .2:
            decls.append(pad + rng.choice(["struct { u16 b; } in;", "union { u8 c; u16 d; } u;"]))
    kw = rng.choice(["struct", "struct Foo", "union", "typedef struct"])
    pre = f"{kw} {{\n" + "\n".join(decls) + "\n};\n"
    stmts = []
    for _ in range(rng.randint(0, 5)):
        v = rng.choice(["1", "-1", "-0x1", "-2", "-1", "-0xFF", "- 1", "-010", "-1 + x", "-1"])
        stmts.append("    " + rng.choice([f"p->{rng.choice(members)} = {v};", f"p.{rng.choice(members)}[2] = {v};", f"*((u16 *) q) = {v};", f"*((u8 *)(q + 4)) = {v};",
                                          f"*((unsigned  short *) q) = {v};", f"*((s16 *) q) = {v};", f"x = {v};", f"*((u8 *) q) == {v};", f"p->{rng.choice(members)} = x;"]))
    if rng.random() < .1:
        stmts.append("    *((u8 *) q) = -1")
    fn = "func_80001000"
    src = pre + f"void {fn}(void) {{\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .15:
        src += common.c_text(rng, 4)
    asm = rng.choice(["addiu $v0, $zero, -1\nsh $v0, 4($a0)", "li $a1, -0x1", "addiu $t0, $0, -255", "addiu $v0, $zero, -2", "ori $v0, $zero, 0xFFFF",
                      "addiu $v0, $zero, -010", "li $v0, -1\naddiu $v1, $zero, -0xff", "addiu $v0, $a0, -1", "", None])
    return [src, rng.choice([fn] * 9 + ["missing"]), asm]


FUNCTIONS = {"member_immediate_signedness.variants": variants}
