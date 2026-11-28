"""Generators for saved_register_argument_repairs: C calls to prototype-less callees and the target's jal/move sequences."""
SYMS = ["D_10", "D_20", "D_8011F3AC"]


def case(rng):
    callees = ["g", "h", "k"]
    protos = "".join(f"s32 {c}();\n" if rng.random() < .85 else f"s32 {c}(int a);\n" for c in callees)
    calls, asm = [], []
    regs = {s: f"$s{i + 1}" for i, s in enumerate(SYMS)}
    for s, r in regs.items():
        asm.append(f"/* 0 */  lui        {r}, %hi({s})\n/* 4 */  addiu      {r}, {r}, %lo({s})\n")
    if rng.random() < .1:
        asm.append("glabel foo\n.set noreorder\n# c\nloop:\n")
    for _ in range(rng.randint(1, 4)):
        c = rng.choice(callees)
        n = rng.randint(0, 2)
        args = [rng.choice(SYMS + ["0x1E", "arg0", "foo(a, b)"]) for _ in range(n)]
        calls.append(f"    {c}({', '.join(args)});\n")
        extra = rng.choice([0, 1, 1, 2])
        for k in range(n + extra):
            r = rng.choice(list(regs.values()))
            ins = rng.choice([f"addu       $a{k}, {r}, $zero", f"move       $a{k}, {r}", f"or         $a{k}, {r}, $zero", f"addiu      $a{k}, $zero, 3"])
            if k == n + extra - 1 and rng.random() < .4:
                asm.append(f"/* 14 */  jal        {c}\n/* 18 */  {ins}\n")
                break
            asm.append(f"/* 10 */  {ins}\n")
        else:
            asm.append(f"/* 14 */  jal        {rng.choice(callees) if rng.random() < .1 else c}\n/* 18 */  nop\n")
        if rng.random() < .1:
            asm.append(rng.choice(["  jr $ra\n", "  beqz $a0, 4\n", "  addu $s1, $s2, $zero\n", "  jalr $t9\n"]))
    src = protos + "\nvoid f(void) {\n" + "".join(calls) + "}\n"
    if rng.random() < .1:
        src = src.replace("f(void)", "g(void)")
    return src, "".join(asm)


def variants(rng):
    src, asm = case(rng)
    return [src, rng.choice(["f"] * 9 + ["zz"]), asm if rng.random() < .97 else ""]


def passed(rng):
    return [case(rng)[1]]


FUNCTIONS = {"saved_register_argument_repairs.variants": variants, "saved_register_argument_repairs.passed": passed}
