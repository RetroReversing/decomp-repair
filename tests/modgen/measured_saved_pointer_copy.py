"""Generators for measured_saved_pointer_copy (tests/module_diff.py): a `jal callee; move $a0, $s1` target against `$s0`."""
import random


def rows(rng, callee):
    t = ["move $s0, $a0", rng.choice(["lw $v0, 4($s0)", "nop", "addiu $sp, $sp, -0x20"]), "move $s1, $s0", "jal %s" % callee, "move $a0, $s1"]
    c = ["move $s0, $a0", "nop", "jal %s" % (callee if rng.random() < .85 else "other"), "move $a0, $s0"]
    if rng.random() < .1:
        t[0] = "move $s0, $a1"
    if rng.random() < .1:
        t.append("lw $a0, 0x10($s0)")
    out = [[" ", x, ""] for x in t] + [[" ", "", y] for y in c]
    if rng.random() < .2:
        out.append([" ", "nop", "nop"])
    return out


def variants(rng):
    callee = rng.choice(["func_80001000", "osSomething", "fn"])
    arg = rng.choice(["arg0", "p", "obj"]) if rng.random() < .93 else callee
    ret = rng.choice([f"    return {callee}({arg});"] * 6 + [f"    return {callee} ( {arg} ) ;", f"    return {callee}(other);", f"    {callee}({arg});"])
    extra = rng.choice([""] * 8 + [ f"    {arg} = 0;", f"    foo(&{arg});", f"    {arg}++;", f"    if ({arg} == 0) {{ x = 1; }}", "    # x"])
    ret2 = ret if rng.random() < .9 else ret + "\n" + ret
    ret_ty = rng.choice(["s32"] * 8 + ["u32"])
    header = rng.choice([""] * 6 + ["#define obj 1\n", "int __repair_saved_pointer;\n", "extern void %s(void *);\n" % callee])
    src = f"{ret_ty} f(void *{arg}) {{\n{extra}\n{ret2}\n}}\n"
    if rng.random() < .1:
        src = src.replace("void *", "int *", 1)
    return [src, rng.choice(["f"] * 9 + ["zz"]), header, rows(rng, callee)]


FUNCTIONS = {"measured_saved_pointer_copy.variants": variants}
