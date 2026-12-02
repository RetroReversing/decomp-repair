"""Generators for param_cursor_each (tests/module_diff.py): the module's own test source (display-list commands written as
`M2C_FIELD(temp, s32 *, 0/4)` through a `void **` cursor, with float-to-unsigned conversions), with commands added and
mutated so locals, extra reads, other widths and the assembly vary."""
from . import common

HEAD = '''extern char D_80001000[];
extern char D_80002000[];

void draw(void **arg0, s32 arg1) {
    f32 temp_f;
    s32 var_v0;
    void *temp_v1;
    void *temp_v1_2;

'''
CMD1 = '''    temp_v1 = *arg0;
    *arg0 = temp_v1 + 8;
    M2C_FIELD(temp_v1, s32 *, 0) = 0xE7000000;
    M2C_FIELD(temp_v1, s32 *, 4) = 0;
'''
CMD2 = '''    temp_v1_2 = *arg0;
    *arg0 = temp_v1_2 + 8;
    M2C_FIELD(temp_v1_2, s32 *, 0) = 0xFD100000;
    temp_f = *(D_80001000 + (arg1 * 4));
    if (temp_f >= 2.1474836e9f) {
        var_v0 = ((s32) (temp_f - 2.1474836e9f) | 0x80000000) & 0xFFFF;
    } else {
        var_v0 = (s32) temp_f & 0xFFFF;
    }
    M2C_FIELD(temp_v1_2, s32 *, 4) = (s32) *(D_80002000 + var_v0);
'''
CMD2_PLAIN = '''    temp_v1_2 = *arg0;
    *arg0 = temp_v1_2 + 8;
    M2C_FIELD(temp_v1_2, s32 *, 0) = 0xFD100000;
    var_v0 = (u16) (u32) arg1;
    M2C_FIELD(temp_v1_2, s32 *, 4) = (s32) *(D_80002000 + var_v0);
'''
ASMS = ["lbu $v0, %lo(D_80002000)($at)\nlwc1 $f0, %lo(D_80001000)($at)\n", "lb $v0, %lo(D_80002000)($at)\n",
        "lbu $v0, %lo(D_80002000)($at)\nlb $v1, %lo(D_80002000)($at)\n", "lhu $v0, %lo(D_80002000)($at)\n",
        "lbu $a0, %lo(D_80001000)($at)\nlbu $v0, %lo(D_80002000)($at)\n", ""]
EDITS = [("void **arg0", "void *arg0"), ("void **arg0", "Gfx **arg0"), ("    *arg0 = temp_v1_2 + 8;", "    *arg0 = temp_v1_2 + 16;"),
         ("    use(var_v0);\n", ""), ("}\n", "    use(var_v0);\n}\n"), ("}\n", "    use(temp_v1);\n}\n"),
         ("0xE7000000;", "var_v0;"), ("    temp_v1 = *arg0;", "    var_v0 = 1;\n    temp_v1 = *arg0;"),
         ("s32 *, 4) = 0;", "s32 *, 4) = temp_v1;"), ("s32 *, 0)", "u32 *, 0x0)"), ("M2C_FIELD", "M2C_FIELD "),
         ("    void *temp_v1_2;\n", "    void *temp_v1_2;\n    s32 other;\n"), ("D_80002000[];", "D_80002000[4];"),
         ("extern char D_80002000[];", "extern u8 D_80002000[];"), ("(s32) *(D_80002000 + var_v0)", "(s32) D_80002000[var_v0] + var_v0"),
         ("temp_v1 + 8", "(void *) temp_v1 + 8"), ("0xFD100000;", "0xFD100000; temp_v1_2 = 1;"), ("    void *temp_v1;\n", ""),
         ("    s32 var_v0;\n", ""), ("    f32 temp_f;\n", "    f32 temp_f;\n    f32 temp_f;\n"), ("ParamCommand", "x"),
         ("    temp_f = *(D_80001000 + (arg1 * 4));", "    temp_f = *(D_80001000 + (arg1 * 4)) + var_v0;")]


def variants(rng):
    r = rng.random()
    if r < .97:
        cmd2 = CMD2 if rng.random() < .75 else CMD2_PLAIN
        extra = ""
        if rng.random() < .25:
            extra = CMD1.replace("temp_v1", "temp_v1_2") .replace("temp_v1_2_2", "temp_v1_2")
        src = HEAD + CMD1 + rng.choice(["", "", "    x = 1;\n"]) + cmd2 + (extra if rng.random() < .3 else "") + "}\n"
        if rng.random() < .05:
            src = src.replace(CMD1, "")
        if rng.random() < .1:
            src = src.replace("}\n", "    use(var_v0);\n}\n") if src.endswith("}\n") else src
    else:
        src = common.c_text(rng, 12)
    src = common.mutate(rng, src, EDITS, rounds=(0, 0, 1, 1, 2))
    return [src, "draw" if rng.random() < .97 else "other", "", rng.choice(ASMS)]


FUNCTIONS = {"param_cursor_each.variants": variants}
