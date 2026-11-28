"""Generators for abs_idiom (tests/module_diff.py): `x = e; if (x < 0) { x = -x; }` sites and target assembly with or without a negate."""

ASM = ["/* 1 */ negu $v0, $a0", "/* 2 */ subu $v0, $zero, $a0", "/* 3 */ sub $t0, $zero, $t1", "/* 4 */ subu $v0, $a1, $a0", "/* 5 */ addu $v0, $a0, $a1",
       "/* 6 */ neg.s $f0, $f2", "/* 7 */ neg $v0,$a0", "negu $v0, $a0", "/* 8 */  sub  $v0 , $zero , $a0", "/* 9 */ sub $v0, $zero", "/* a */ nop", "", "/* b */ negu $v0, $a0 \r\n"]
TYPES = ["s32", "int", "u8", "unsigned  short", "float", "s16", "signed char", "f32"]


def site(rng):
    v = rng.choice(["x", "y", "d"])
    lead = rng.choice(["    ", "\t", ""])
    k = rng.random()
    expr = rng.choice(["a - b", "foo(1)", v, "p->x", "a + 1"])
    cond = rng.choice([v, v, expr, "other"])
    tail = rng.choice(["", "", "", " else { z = 0; }", "\n    else y = 1;"])
    if k < .55:
        return f"{lead}{v} = {expr};\n{lead}if ({cond} < 0) {{ {v} = -{v}; }}{tail}"
    return f"{lead}if ({v} < 0) {{\n{lead}    {v} = - {v};\n{lead}}}{tail}"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    decls = "".join(f"    {rng.choice(TYPES[:5] if rng.random() < .8 else TYPES)} {v};\n" for v in ["x", "y", "d"] if rng.random() < .85)
    proto = rng.choice(["", "", "int abs(int);\n", "extern s32 abs(s32 x);\n"])
    body = "\n".join(site(rng) for _ in range(rng.randint(1, 3)))
    src = f"{proto}void {name}(s32 a) {{\n{decls}{body}\n}}\n"
    asm = "\n".join(rng.choice(ASM) for _ in range(rng.randint(0, 3))) if rng.random() < .95 else rng.choice(ASM)
    return [src, name if rng.random() < .95 else "g", asm, rng.choice(["", "", "int abs(int);", "extern int abs(int);"])]


def negates_args(rng):
    return ["\n".join(rng.choice(ASM) for _ in range(rng.randint(0, 3)))]


FUNCTIONS = {"abs_idiom.variants": args, "abs_idiom.negates": negates_args}
