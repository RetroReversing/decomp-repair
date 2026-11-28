"""Generators for measured_kmc_second_call_argument (tests/module_diff.py)."""
NAME = "func_80001234"


def rows(rng, call, hit):
    out = []
    for i in range(rng.randint(20, 30)):
        out.append([" ", rng.choice(["addu $v0, $v0, $a1", "lw $t0, 0x10($sp)", "nop", "jr $ra", "sw $a0, 0x%x($sp)" % (4 * i)]), ""])
    at = rng.randint(2, len(out) - 4)
    seq = [" ", "move $a0, $s0", ""], [" ", "jal " + call, ""], ["<", "addiu $a1, $zero, 0x3" if rng.random() < .5 else "addiu $a1, $zero, 3", ""]
    if not hit:
        seq = [" ", "move $a0, $s0", ""], [" ", "jal " + call, ""], [" ", "addiu $a1, $zero, 3", ""]
    out[at:at] = [list(x) for x in seq]
    if hit:
        out.append(["-", "jal " + call, ""])
    if rng.random() < .1:
        out = out[:rng.randint(0, 15)]
    return out


def variants(rng):
    call = rng.choice(["func_80001000", "func_80002000", "foo"])
    hit = rng.random() < .8
    r = rows(rng, call, hit)
    if rng.random() < .1:
        r = [x for x in r if x[1] != "addiu $a1, $zero, 3"]
    header = rng.choice(["", "", "", "s32 %s();\n" % call, "void bar(void);"])
    decl = "" if rng.random() < .15 else "s32 %s();\n" % call
    n = rng.choice([1, 1, 1, 1, 2, 0])
    uses = "".join("    %s(%s);\n" % (call, rng.choice(["arg0", "x", "1"] if n and rng.random() < .8 else ["arg0"])) for _ in range(n))
    if rng.random() < .1:
        uses += "    y = %s;\n" % call + "    %s(arg0, 1);\n" % call
    src = decl + "void %s(s32 arg0) {\n    s32 x;\n%s}\n" % (NAME, uses)
    return [src, NAME if rng.random() < .95 else "x", header, r]


FUNCTIONS = {"measured_kmc_second_call_argument.variants": variants}
