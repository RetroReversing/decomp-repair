"""Generators for measured_byte_clear_base: a byte-table clearing loop draft, and the target/candidate MIPS rows (15-30)."""
NAMES = ["clear", "func_80001234"]
PERTURB = ["table", "arg", "same", "spaces", "extern", "decl", "args", "note", "volatile", "once", "cand", "tnop", "short", "long", "hexE", "bound"]

TARGET = ["move $a1, $zero", "andi $a0, $a0, 0xff", "lui $v1, %hi(tbl)", "addiu $v1, $v1, %lo(tbl)", "sll $v0, $a0, 3",
          "subu $v0, $v0, $a0", "sll $v0, $v0, 1", "addu $v1, $v0, $v1", "andi $v0, $a1, 0xff", "addu $v0, $v1, $v0",
          "sb $zero, ($v0)"] + ["nop"] * 6
CAND = ["move $a1, $zero"] * 4 + ["andi $v0, $v1, 0xff", "addu $v0, $a0, $v0"] + ["nop"] * 10


def source(rng, name, p):
    tbl = "other" if p == "table" else "tbl"
    arg = "i" if p == "same" else "arg"
    sp = "( " if p == "spaces" else "("
    sp2 = " )" if p == "spaces" else ")"
    bound = "0x10U" if p == "bound" else "0xEU"
    decl = {"extern": "extern int tbl[];\n", "decl": ""}.get(p, f"extern char {tbl}[];\n")
    sig = f"void {name}(s32 {arg})" if p != "args" else f"void {name}(s32 {arg}, s32 q)"
    note = "/* c */ " if p == "note" else ""
    local = "" if p == "decl" else "    s32 i;\n"
    vol = "volatile " if p == "volatile" else ""
    loop = (f"    i = 0;\n    do {{\n        {note}*{sp}{sp}{sp}{arg} & 0xFF{sp2} * 0xE{sp2} + {tbl} + ({'i'} & 0xFF){sp2} = 0;\n"
            f"        i += 1;\n    }} while ((u32) (i & 0xFF) < {bound});\n")
    if p == "once":
        loop += loop
    return f"{decl}{sig} {{\n{vol}{local}{loop}}}\n"


def rows(rng, p):
    t = [x.replace("tbl", "other") if p == "table" else x for x in TARGET]
    c = list(CAND)
    if p == "tnop":
        t[rng.randrange(len(t))] = "nop"
    if p == "cand":
        c[4] = "nop"
    n = 14 if p == "short" else 31 if p == "long" else rng.choice([17, 17, 20])
    return [(" ", t[i] if i < len(t) else "", c[i] if i < len(c) else "") for i in range(n)]


def args(rng):
    name = rng.choice(NAMES)
    p = rng.choice(PERTURB + [None] * 25)
    src = source(rng, name, p).replace("i & 0xFF) < 0x10U", "i & 0xFF) < 0x10U")
    # the loop's index is spelled `i` throughout
    return [src, name if rng.random() < .97 else "zz", "", rows(rng, p)]


FUNCTIONS = {"measured_byte_clear_base.variants": args}
