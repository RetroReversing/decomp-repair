"""Generators for callback_pointer_local (tests/module_diff.py): a callback stored into a record field and called back
through a field of the same offset, with a listing that calls through the offset and builds the callback's address."""


def args(rng):
    off = rng.choice(["0xA0", "0xA0", "0xA0", "0xA4", "160"])
    fn = rng.choice(["func_80021000", "func_80021000", "func_80022000"])
    ptr = rng.choice(["void (**)(void *)", "void (**)(void *)", "s32 (**)(void *, s32)", "void *", "void (**)(void)", "void  (**)  (void *)"])
    decl = rng.choice([f"void {fn}(void *);", f"extern M2C_UNK {fn};", "", f"s32 {fn}(void *, s32);"])
    store_val = rng.choice([f"&{fn}", fn, "0"])
    stmts = [f"    M2C_FIELD(arg1, {ptr}, {off}) = {store_val};"]
    if rng.random() < .4:
        stmts.append(f"    M2C_FIELD(arg2, {ptr}, {off}) = &func_80022000;")
    stmts.append("    temp_a = M2C_FIELD(arg0, void *, 0x4);")
    lhs = rng.choice(["", "", "r = ", "arg3 = "])
    callarg = rng.choice(["arg0", "arg0, 1", ""])
    call = f"    {lhs}M2C_FIELD(arg0, {ptr}, {off})({callarg});"
    if rng.random() < .1:
        call = call.replace(";", "")
    stmts.append(call)
    if rng.random() < .3:
        stmts = ["    while (arg3) {"] + ["    " + x for x in stmts] + ["    }"]
    src = decl + "\n\nvoid func_80020000(void *arg0, void *arg1, void *arg2, s32 arg3) {\n    void *temp_a;\n    s32 r;\n\n" + "\n".join(stmts) + "\n}\n"
    hexoff = rng.choice(["0xA0", "0xA0", "0xA4", "160"])
    asm = [f"lui $v0, %hi({fn})", f"addiu $v0, $v0, %lo({fn})", f"sw $v0, {hexoff}($a1)", f"lw $v1, {hexoff}($a0)", "nop",
           rng.choice(["jalr $v1", "jalr $v1", "jr $v1", "jalr $t9", "nop"]), "nop"]
    if rng.random() < .1:
        asm.insert(2, "lui $v0, %hi(other)")
    listing = "glabel func_80020000\n" + "\n".join("    /* 0 */  " + a for a in asm) + "\nendlabel func_80020000\n"
    if rng.random() < .05:
        listing = ""
    header = rng.choice(["", "", f"void {fn}(void *);\n"])
    return [src, rng.choice(["func_80020000"] * 19 + ["nope"]), header, rng.choice(["mips"] * 19 + ["arm"]), listing]


FUNCTIONS = {"callback_pointer_local.variants": args}
