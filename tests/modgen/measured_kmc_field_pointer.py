"""Generators for measured_kmc_field_pointer.variants (tests/module_diff.py): a field pointer reloaded after a call."""


def noise(rng):
    return rng.choice(["nop", "addiu $sp, $sp, -0x18", "sw $ra, 0x14($sp)", "lw $a0, 0x10($a1)", "jr $ra", "lw $v1, 0x0($a0)", "li $a1, 0x00ff"])


def rows(rng):
    n = 30 if rng.random() < .93 else rng.choice([29, 31])
    r = [(" ", noise(rng), noise(rng)) for _ in range(n)]
    slots = rng.sample(range(n), 6)
    r[slots[0]] = (" ", "addiu $s1, $v1, 4", "addiu $s1, $v1, 0x4") if rng.random() < .95 else (" ", "addiu $s1, $v1, 8", "x")
    r[slots[1]] = (" ", "jal func_80002000", "jal func_80002000") if rng.random() < .93 else (" ", "nop", "nop")
    r[slots[2]] = ("r", "sb $zero, 7($s1)", "sb $zero, 11($s1)") if rng.random() < .93 else ("r", "sb $zero, 7($s1)", "nop")
    r[slots[3]] = (" ", "sb $zero, 0x7($s1)", "sb $zero, 7($s1)") if rng.random() < .93 else (" ", "nop", "nop")
    r[slots[4]] = ("r", "addiu $s1, $v1, 4", "slti $v0, $a0, 4") if rng.random() < .93 else ("r", "nop", "nop")
    return r


def variants(rng):
    base = rng.choice(["temp_v1", "var_s1", "p"])
    decl = rng.choice(["    void *%s;\n", "    void *%s;\n", "    s32 *%s;\n", "    void * %s ;\n"]) % base
    assign = "    %s = M2C_FIELD(arg0, void *, 0);\n" % base
    if rng.random() < .1:
        assign += "    %s = M2C_FIELD(arg0, void *, 4);\n" % base
    between = rng.choice(["    func_80002000(arg0);\n", "    func_80002000(arg0);\n", "    x = 1;\n", "    if (x) {\n        g();\n    }\n"])
    after = rng.choice(["", "", "    %s += 1;\n" % base, "    %s = 0;\n" % base, "    q = &%s;\n" % base, "    volatile int v;\n"])
    field = rng.choice(["M2C_FIELD((%s + 4), s8 *, 7)", "M2C_FIELD(( %s + 4 ), s8 *, 7)", "M2C_FIELD((%s + 8), s8 *, 7)", "M2C_FIELD((%s + 4), s16 *, 7)"]) % base
    src = "void func_80001000(void *arg0)\n{\n%s%s%s%s    %s = 0;\n}\n" % (decl, assign, between, after, field)
    if rng.random() < .1:
        src = src.replace(assign, "")
    return [src, "func_80001000" if rng.random() < .96 else "nope", "", rows(rng)]


FUNCTIONS = {"measured_kmc_field_pointer.variants": variants}
