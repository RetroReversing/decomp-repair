"""Generators for scoped_cursor_entry and scoped_global_reset (tests/module_diff.py), from the modules' own test samples."""
from . import jcommon


def cursor_case(rng):
    off = rng.choice(["0xC", "0xc", "12", "0x0C", "0x00c", "16", "0x10", "0xC", "0xc", "12", "0x0C", "0x00c", "16", "0x10", "0", "0x0", "07", "1" * 3, "0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"])
    lbl = rng.choice(["scan", "again", "L1"])
    cur = rng.choice(["cursor", "p"])
    src = (f"void f(char *base) {{\n    u16 **{cur};\n    char *item;\n    {rng.choice(['', '', '', 'x = 1;\n    ', 'if (a) ', ';', '/* c */'])}"
           f"{cur} = (u16 **) (base + {off});\n{lbl}:\n    item = (char *) (*{cur});\n    if (accept(item)) return;\n"
           f"    {cur} += 3;\n    {rng.choice(['goto', 'goto', 'goto', 'break;'])} {lbl};\n}}")
    src = jcommon.mutate(rng, src, [("scan", ["xx"]), ("(*cursor)", ["(*other)", "( * cursor )"])], .05, .05)
    try:
        n = int(off, 0)
    except ValueError:
        n = 12
    disp = rng.choice([str(n), hex(n), "0x" + "0" + format(n, "x"), "0xc"])
    reg = rng.choice(["$s2", "$s2", "$s7"])
    asm = rng.choice([f"addiu $s2, $s7, {disp}\n.L{lbl}:\nlw $s1, 0({reg})\n", f"addiu $s2, $s7, {disp}\nlw $s1, ({reg})\n",
                      f"/* 1 */ addiu $s2, $s7, {disp}\n\n .Lx:\n lw $s1, 0x0({reg})\n", f"ADDIU $s2, $s7, {disp}\nLW $s1, 0({reg})\n",
                      f"addiu $s3, $s7, {disp}\nlw $s1, 0($s3)\n", f"addiu $s2, $s7, {disp}\nsw $s1, 0($s2)\n"])
    return [src, rng.choice(["f"] * 9 + ["g"]), rng.choice(["mips"] * 9 + ["x86", None, "MIPS"]), asm]


def reset_case(rng):
    syms = rng.sample(["a", "b", "c", "flag", "count", "old_c", "ready", "i", "x"], 5) if rng.random() < .1 else ["a", "b", "c", "flag", "count"]
    a, b, c, flag, count = syms
    decl = [f"extern s8 {a};", f"extern s8 {b};", f"extern u8 {c};", f"extern s32 {flag};", f"extern s32 {count};"]
    src = "\n".join(decl) + (f"\nvoid f(void) {{\n    if (ready != 0) {{\n        {a} = 0; {b} = 0; {c} = 0;\n"
                             f"        {{ s32 x = old_x; s32 y = old_y; new_x = x; new_y = y; }}\n        {flag} = 0;\n        i = 0;\n"
                             f"        if ({count} > 0) {{ scan(); }}\n    }}\n}}")
    src = jcommon.mutate(rng, src, [("extern u8", ["extern u16", "extern s8", "extern s32"]), ("extern s32 flag", ["extern s8 flag"]),
                                    ("new_x = x", ["new_x = y"]), ("ready != 0", ["ready"])], .08)
    asm = (f"sb $zero, %lo({a})($at)\nsb $zero, %lo({b})($at)\nsb $zero, %lo(old_c)($at)\nlw $v0, %lo(old_x)($v0)\nlw $v1, %lo(old_y)($v1)\n"
           f"sw $v0, %lo(new_x)($at)\nsw $v1, %lo(new_y)($at)\nlw $v0, %lo(old_count)($v0)\nsw $zero, %lo({flag})($at)\n")
    asm = jcommon.mutate(rng, asm, [("sb $zero, %lo(b)", ["sb $v0, %lo(b)"]), ("%lo(old_x)", ["%lo(other)"]), ("sw $zero", ["sw $v0"])], .1)
    if rng.random() < .1:
        asm = "/* c */ " + asm.replace("\n", " /* x */\n")
    return [src, rng.choice(["f"] * 9 + ["g"]), rng.choice(["mips"] * 9 + ["x86", None]), asm]


FUNCTIONS = {"scoped_cursor_entry.variants": cursor_case}
