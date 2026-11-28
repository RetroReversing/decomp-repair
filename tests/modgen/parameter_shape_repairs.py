"""Generators for parameter_shape_repairs (tests/module_diff.py): functions whose parameter is only read as `(arg & K)`,
and m2c-typed integer parameters that the target's entry block moves into float registers."""


def params(rng):
    kinds = [rng.choice(["s32", "u32", "int", "M2C_UNK", "M2C_UNK32", "f32", "void *", "u8", "float", "unsigned int", "char *"]) for _ in range(rng.randint(0, 5))]
    return kinds, ", ".join(f"{k}{'' if k.endswith('*') else ' '}arg{i}" for i, k in enumerate(kinds))


def uses(rng, n):
    out = []
    for _ in range(rng.randint(1, 3)):
        a = f"arg{rng.randrange(max(n, 1))}"
        k = rng.choice(["0x1E000", "0x1e000", "255", "0xFFu", "1"] if rng.random() < .85 else ["0x1E000", "255"])
        out.append(rng.choice([f"x = ({a} & {k});", f"if (({a} & {k}) != 0) {{ y = 1; }}", f"x = {a};", f"z = ({a}  &  {k}U) + ({a} & {k});", f"foo({a}->f);", f"x = ({a} & {k}) + ({a} & 7);"]))
    return out


def src(rng):
    kinds, plist = params(rng)
    decls = rng.choice(["", "    s32 i;\n", "    s32 i, j;\n    u8 *p, *q;\n", "    int a[4];\n", "    s32 i;\n    foo();\n    s32 j;\n"])
    body = "\n    ".join(uses(rng, len(kinds)))
    name = rng.choice(["f"] * 19 + ["g"])
    sig = f"{rng.choice(['void', 's32', 'static void'])} {name}({plist or 'void'})"
    if rng.random() < .05:
        sig = f"{rng.choice(['void', 's32'])} {name}"
    return f"{sig} {{\n{decls}    {body}\n}}\n", name, kinds


def asm(rng, nparams):
    lines = []
    for _ in range(rng.randint(0, 4)):
        lines.append(rng.choice([f"mtc1 $a{rng.randrange(4)}, $f{rng.choice([12, 14, 2])}", "addiu $sp, $sp, -0x18", "lw $t0, 0($a0)", "mtc1 $a1, $fs2", "jal foo", "b .L1", "mtc1 $a0,$f0"]))
    return "\n".join(lines)


def args(rng):
    s, name, kinds = src(rng)
    return [s, rng.choice([name] * 19 + ["h"]), asm(rng, len(kinds)) if rng.random() < .93 else rng.choice(["", None])]


def two(rng):
    a = args(rng)
    return a[:2]


def three(rng):
    return args(rng)


FUNCTIONS = {"parameter_shape_repairs.variants": args, "parameter_shape_repairs.mask_hoist": two, "parameter_shape_repairs.float_parameters": three}
