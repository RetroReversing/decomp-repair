"""Generators for loaded_stack_arguments (tests/module_diff.py): a call short of the words the target copies from the caller's records."""

PROTOS = ["int g(void *, int, int, int);\n"] * 8 + ["int g();\n", "int g(void);\n", "int g(void *, int, ...);\n", "", "int g(int, int);\n"]
OFFS = ["0x0", "0x4", "0x8", "4", "-0x4", "0", "08"]


def asm_for(rng, callee):
    lines = ["lui        $v0, %hi(D_0)", "addiu      $sp, $sp, -0x28", "bnez       $v0, .L1", "sw         $ra, 0x20($sp)"]
    arms = rng.randint(1, 2)
    for arm in range(arms):
        if arm:
            lines.append(".L1:")
        n_stack = rng.choice([2] * 8 + [1, 3, 0])
        for k in range(n_stack):
            op = rng.choice(["lwc1", "lwc1", "lw"])
            reg = rng.choice(["$a2", "$a1"] * 5 + ["$a3", "$a0", "$t0"])
            off = rng.choice(OFFS) if rng.random() < .1 else ["0x0", "0x4", "0x8"][k % 3]
            lines.append(f"{op}       $fv0, {off}({reg})")
            lines.append(f"{rng.choice(['swc1', 'swc1', 'sw'])}       $fv0, {hex(0x10 + 4 * k) if rng.random() < .95 else '0x20'}($sp)")
        if rng.random() < .15:
            lines.append(rng.choice(["move       $a2, $zero", "addiu $a1, $a1, 4"]))
        for r in (1, 2, 3):
            if rng.random() < .85:
                lines.append(f"lw         $a{r}, {OFFS[(r - 1) % 3] if rng.random() < .95 else rng.choice(OFFS)}($a0)")
        lines.append(f"lui        $a0, %hi(D_{arm + 1})")
        if arm == 0 and arms == 2:
            lines += [rng.choice(["j          .L2", "b .L2"]), f"addiu      $a0, $a0, %lo(D_1)"]
        else:
            lines.append(f"addiu      $a0, $a0, %lo(D_{arm + 1})")
    lines += [".L2:", f"jal        {callee}", "nop", "lw         $ra, 0x20($sp)"]
    return "\n".join(lines) + "\n"


def args(rng):
    name = rng.choice(["f"] * 12 + ["Foo::bar"])
    params = rng.choice(["void *a, void *b, float *c"] * 12 + [ "void *a, void *b", "int a, int b, int c", "void *a, double b", "void *a, void *b, float *c, void *d, int e", "void"])
    n = rng.choice([4] * 10 + [5, 3, 6])
    body_args = ["&D_1", "M(a, 0)", "M(a, 4)", "M(a, 8)", "x", "y"][:n]
    arms = rng.choice([1, 2, 2])
    calls = ""
    for k in range(arms):
        a = list(body_args)
        a[0] = f"&D_{k + 1}"
        calls += f"        g({', '.join(a)});\n"
    source = f"{rng.choice(PROTOS)}extern int D_0, D_1, D_2;\nvoid {name}({params}) {{\n    if (D_0 == 0) {{\n{calls}    }}\n}}\n"
    asm = asm_for(rng, rng.choice(["g"] * 19 + ["h"])) if rng.random() < .95 else ""
    header = rng.choice(["", "", "", "int g();", "extern int h(void);"])
    return [source, name if rng.random() < .95 else "other", asm, header]


def loads(rng):
    return [asm_for(rng, "g")]


FUNCTIONS = {"loaded_stack_arguments.variants": args, "loaded_stack_arguments.target_loads": loads}
