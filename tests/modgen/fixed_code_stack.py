"""Generators for fixed_code_stack: the fixed Huffman table body, its assembly evidence and the local table, each perturbed."""
import sys

sys.path.insert(0, "src")

REQUIRED = ["addiu $sp, $sp, -1200", "sw $s0, 1184($sp)", "addiu $v0, $sp, 604", "addiu $v1, $sp, 608", "addiu $s0, $zero, 143", "addiu $s0, $zero, 144",
            "addiu $v0, $v0, -4", "addiu $v1, $v1, 4", "slti $v0, $s0, 256", "slti $v0, $s0, 280", "slti $v0, $s0, 288", "slti $v0, $s0, 30",
            "addiu $a1, $zero, 288", "addiu $a1, $zero, 30", "addiu $a2, $zero, 257"]
HEX = {"addiu $sp, $sp, -1200": "addiu $sp, $sp, -0x4B0", "addiu $s0, $zero, 143": "addiu $s0, $zero, 0x8F", "slti $v0, $s0, 256": "slti $v0, $s0, 0x100",
       "addiu $a1, $zero, 288": "addiu  $a1,  $zero,  0x120"}
BODY = ("if (M2C_FIELD(&{state}, s32 *, {lit}) == 0) {{ {rev} = 0x8F; {first} = &sp25C; do {{ *{first} = 8; {rev} -= 1; {first} -= 4; }} while ({rev} >= 0); "
        "{cnt} = 0x90; {second} = &sp260; do {{ *{second} = 9; {cnt} += 1; {second} += 4; }} while ({cnt} < 0x100); "
        "if ({cnt} < 0x118) {{ {third} = &(&sp20[0])[{cnt}]; do {{ *{third} = 7; {cnt} += 1; {third} += 4; }} while ({cnt} < 0x118); }} "
        "if ({cnt} < 0x120) {{ {fourth} = &(&sp20[0])[{cnt}]; do {{ *{fourth} = 8; {cnt} += 1; {fourth} += 4; }} while ({cnt} < 0x120); }} "
        "{ls} = {cast}&{state} + {lb}; M2C_FIELD(&{state}, s32 *, {lb}) = 7; {lr} = huft_build(&sp20[0], 0x120, 0x101, &{ll}, &{le}, {ls} - 8, {ls}); "
        "{st} = {lr}; if ({st} != 0) {{ M2C_FIELD({ls}, s32 *, -8) = 0; return {lr}; }} "
        "{fifth} = &sp20[0]; do {{ *{fifth} = 5; {st} += 1; {fifth} += 4; }} while ({st} < 0x1E); "
        "{ds} = {cast}&{state} + {db}; M2C_FIELD(&{state}, s32 *, {db}) = 5; {dr} = huft_build(&sp20[0], 0x1E, 0, &{dl}, &{de}, {ds} - 8, {ds}); "
        "if ({dr} >= 2) {{ huft_free(M2C_FIELD(&{state}, s32 *, {lit})); M2C_FIELD(&{state}, s32 *, {lit}) = 0; return {dr}; }} goto {done}; }} "
        "{done}: return inflate_codes(M2C_FIELD(&{state}, s32 *, {lit}), M2C_FIELD(&{state}, s32 *, {dist}), "
        "M2C_FIELD(&{state}, s32 *, {lb}), M2C_FIELD(&{state}, s32 *, {db})) != 0;")


def make(rng):
    f = dict(state="table_state", lit=16, dist=20, lb=24, db=28, rev="remaining", cnt="index", st="count", lr="literal_result", dr="distance_result",
             first="first", second="second", third="third", fourth="fourth", fifth="tail", ls="left", ds="right", ll="lengths", le="length_extra",
             dl="distances", de="distance_extra", done="decode", cast="(char *)")
    if rng.random() < .25:
        f["state"] = rng.choice(["st", "huft_state"])
    if rng.random() < .1:
        f["cast"] = ""
    if rng.random() < .1:
        f["lit"], f["dist"], f["lb"], f["db"] = "0x10", "0x14", "0x18", "0x1C"
    if rng.random() < .15:
        f["lit"], f["dist"], f["lb"], f["db"] = 16, 20, 24, 28
        f[rng.choice(["dist", "lb", "db"])] = rng.choice([21, 4, 40])
    if rng.random() < .05:
        f["fifth"] = f["first"]
    if rng.random() < .05:
        f["lit"] = "010"
    return f


def args(rng):
    f = make(rng)
    body = BODY.format(**f)
    if rng.random() < .12:
        body = body.replace(rng.choice(["0x118", "huft_free", "+= 4", "goto", "!= 0;"]), "X", 1)
    name = rng.choice(["rebuild_tables"] * 9 + ["inflate_fixed"])
    sig = rng.choice([f"s32 {name}(void)"] * 9 + [f"int {name}(void)", f"s32 {name}(int a)", f"s32  {name}( void )"])
    local = ("s32", "s32*", "void*")
    loc = {"sp25C": "s32", "sp260": "s32"}
    for k in ("rev", "cnt", "st", "lr", "dr"):
        loc[f[k]] = "s32"
    for k in ("first", "second", "third", "fourth", "fifth"):
        loc[f[k]] = "s32*"
    for k in ("ls", "ds"):
        loc[f[k]] = "void*"
    if rng.random() < .1:
        loc[f["fifth"]] = "s32"
    if rng.random() < .05:
        loc["extra"] = "s32"
    decls = "".join(f"    {t} {n};\n" for n, t in loc.items())
    src = f"{sig}\n{{\n{decls}    {body}\n}}\n"
    rows = list(REQUIRED) + [f"jal huft_build", "jal huft_build", "jal huft_free", "jal inflate_codes", "addiu $a0, $sp, 32", "addiu $a0, $sp, 32",
                             "addu $s0, $v0, $zero", "addu $s0, $v0, $zero"]
    st = f["state"]
    for k in ("lit", "dist", "lb", "db"):
        v = f[k]
        v = int(v, 16) if isinstance(v, str) and v.startswith("0x") else v
        rows.append(f"lw $a0, %lo({st} + {v})($v0)")
    for k in ("ll", "le", "dl", "de"):
        rows.append(f"addiu $a2, $a2, %lo({f[k]})")
    r = rng.random()
    if r < .1:
        rows.remove(rng.choice(REQUIRED))
    elif r < .15:
        rows.append("jal other")
    elif r < .2:
        rows.pop(rng.randrange(len(rows)))
    elif r < .23:
        rows.append("addiu $a0, $sp, 32")
    rows = [HEX.get(x, x) if rng.random() < .4 else x for x in rows]
    if rng.random() < .1:
        rows = [("  " + x if rng.random() < .3 else x) for x in rows]
    pre = rows[:15]; rng.shuffle(pre); rows = pre + rows[15:]
    if rng.random() < .05:
        rows = []
    end = src.rindex("}") if rng.random() < .9 else rng.randint(0, len(src))
    return [src, name if rng.random() < .96 else "other", loc, body, end, rows]


def lines_only(rng):
    return [args(rng)[5]]


def wr_rewrite(source, name, loc, body, end, lines):
    from decomprepair import fixed_code_stack
    from decomprepair.integer_repair_support import view
    part = view(source, name)
    if part is None:
        return None
    return fixed_code_stack.rewrite(part, name, loc, body, end, lines)


def wr_applies(lines):
    from decomprepair import fixed_code_stack
    return fixed_code_stack.applies(lines)


FUNCTIONS = {"fixed_code_stack.rewrite": args, "fixed_code_stack.applies": lines_only, "fixed_code_stack.evidence": lines_only}
WRAPPERS = {"fixed_code_stack.rewrite": wr_rewrite}
