"""Generators for array_index_from_one (tests/module_diff.py): local arrays used only through `name[index]`."""


def use(rng, a, n):
    idx = rng.choice([str(rng.randrange(max(n, 1))), f"0x{rng.randrange(max(n, 1)):x}", "i", "i + 1", "(i)", "j*2", " 2 ", "a[1]"])
    form = rng.choice(["{a}[{i}].x = 1;", "t = {a}[{i}].y;", "foo(&{a}[{i}]);", "{a}[{i}] = {a}[0];"] * 2 + ["bar({a});", "foo(&{a});", "t = sizeof({a});", "t = sizeof ({a}) / 4;", "x.{a}[1] = 2;"])
    return form.format(a=a, i=idx)


def source(rng):
    a = rng.choice(["pts", "arr"])
    n = rng.randint(1, 5) if rng.random() < .95 else rng.choice([0, 65, 99])
    ty = rng.choice(["Vec3", "s32", "unsigned int", "struct V", "const s16", "return"])
    pad = rng.choice(["", "", "", "  ", "\t"])
    vol = rng.choice([""] * 12 + ["volatile int v;", "asm(\"nop\");", "#ifdef X\n#endif"])
    uses = "\n    ".join(use(rng, a, n) for _ in range(rng.randint(0, 4)))
    two = rng.choice(["", "", "Vec3 other[2];\n    other[0].x = 1;"])
    return f"void f(int i, int j) {{\n{pad}    {ty} {a}[{n}];\n    {two}\n    {vol}\n    {uses}\n}}\n"


def args(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"]), rng.choice(["", "", "lw $a0, 0x10($sp)", "addiu $sp, $sp, -8", "lw $v0, 0($a0)", "sw $v0, 4 ( $sp )"])]


FUNCTIONS = {"array_index_from_one.variants": args}
