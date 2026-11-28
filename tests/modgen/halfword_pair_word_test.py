"""Generators for halfword_pair_word_test (tests/module_diff.py): a cleared halfword pair tested as one word, varied."""
NAMES = ["f", "func_80001000"]


def variants(rng):
    name = rng.choice(NAMES)
    off = rng.choice([0x178, 0x17A, 0x20, 8])
    lit = rng.choice([hex(off), hex(off), hex(off).upper().replace("0X", "0x"), str(off), "0%o" % off if rng.random() < .1 else str(off)])
    ty = rng.choice(["s16", "u16", "short", "unsigned short", "s16", "u16", "s16", "s32"])
    cmp_ = rng.choice(["== 0", "!= 0", "== 0", "!= 0", "== 0", "== 1", "!= 0x00", "== 0.5", "== 0x0"])
    cast = rng.choice(["", "", "(s32) "])
    read = f"{cast}*(({ty} *) (p + {lit}))"
    if rng.random() < .15:
        read = f"{cast}*(({ty} *) ((p + {lit}) + i * 2))"
    stmt = rng.choice([f"if ({read} {cmp_}) {{ x = 1; }}", f"if (({read}) {cmp_}) {{ x = 1; }}", f"x = {read};",
                       f"if (({read}) {cmp_}) {{ x = 1; }}\n  if ({read} {cmp_}) {{ y = 1; }}"])
    source = f"void {name}(char *p, int i)\n{{\n  int x;\n  {stmt}\n}}\n"
    asm = "\n".join(rng.choice([f"lw $v0, {hex(off)}($s2)", f"lw $v0, -{hex(off)}($s2)", "lh $v0, 0x178($s2)", "lw $a0, 0x4($sp)",
                                f"lw $v0, 0x{off:X}($s2)"]) for _ in range(rng.choice([1, 1, 2, 3, 0])))
    asm = (f"lw $v0, {hex(off)}($s2)\n" if rng.random() < .75 else "") + asm
    arch = "mips" if rng.random() < .95 else "x86"
    return [source, name if rng.random() < .97 else "zz", arch, asm]


FUNCTIONS = {"halfword_pair_word_test.variants": variants}
