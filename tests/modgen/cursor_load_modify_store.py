"""Generators for cursor_load_modify_store (tests/module_diff.py): `p = G++;` after plain stores, with a listing that
loads the cursor, stores elsewhere, and stores it back (or not)."""

def args(rng):
    g = rng.choice(["D_80177E18", "D_80177E18", "cur", "D_1"])
    hdr_decl = f"extern CursorRec8 *{g};"
    stores = ["    M2C_FIELD(arg0, s32 *, 0x10) = arg1;", "    temp = arg1;", "    D_other = 5;", "    foo(arg1);", f"    {g} = 0;",
              "    arg0->x = 1;", "    M2C_FIELD(arg0, s32 *, 0x14) = temp;", "    return;"]
    n = rng.randint(0, 3)
    body = [rng.choice(stores[:4] + stores[:3] + stores[4:]) for _ in range(n)]
    step = rng.choice([f"    temp_t0 = {g}++;"] * 8 + [f"    temp_t0 = {g}--;", f"    {g}++;", f"    temp_t0 = {g}  ++ ;", f"    {g} = {g}++;"])
    tail = rng.choice(["    temp_t0->w0 = 0xFA000000;", "    temp_t0->w1 = arg1;"])
    if rng.random() < .3:
        body.append("    while (arg1) {")
        body.append(rng.choice(stores[:3]))
        body.append(step)
        body.append("    }")
        step = "    other();"
    src = "typedef struct { s32 w0; s32 w1; } CursorRec8;\n"
    if rng.random() < .75:
        src += hdr_decl + "\n"
    src += "\nvoid func_80040000(void *arg0, s32 arg1) {\n    CursorRec8 *temp_t0;\n    s32 temp;\n\n" + "\n".join(body + [step, tail]) + "\n}\n"
    asm = ["lui $v0, %hi(" + g + ")", f"lw $t0, %lo({g})($v0)"]
    if rng.random() < .85:
        asm.append(rng.choice(["sw $a1, 0x10($a0)", "sw $a1, %lo(D_other)($v0)", "nop"]))
    asm.append("addiu $v1, $t0, 0x8")
    if rng.random() < .9:
        asm.append(f"sw $v1, %lo({g})($v0)")
    if rng.random() < .2:
        asm.append("lw $t2, 0x4($sp)")
    listing = "glabel func_80040000\n" + "\n".join("    /* 0 */  " + a for a in asm) + "\nendlabel func_80040000\n"
    if rng.random() < .05:
        listing = ""
    header = rng.choice(["", "", hdr_decl + "\n", "/* c */ " + hdr_decl + " // x\n", "/* unterminated\n" + hdr_decl])
    return [src, rng.choice(["func_80040000"] * 19 + ["nope"]), header, rng.choice(["mips"] * 19 + ["arm"]), listing]


FUNCTIONS = {"cursor_load_modify_store.variants": args}
