"""Generators for callee_name_repairs (tests/module_diff.py): a function calling an overlay-named callee, plus its jal listing."""
import random


def variants(rng):
    old = rng.choice(["func_80001000", "func_8000ABCD_overlay", "func_0", "helper", "func_80002000"])
    new = rng.choice(["func_80010000", "real_name", "func_80099999_x", "other"])
    others = rng.sample(["foo", "bar", "baz", "if"], rng.randint(0, 2))
    n_old = rng.choice([1, 1, 1, 2])
    calls = [old] * n_old + others
    rng.shuffle(calls)
    decl_old = rng.choice([f"extern void {old}(s32 a);", f"void {old}();", f"extern s32 *{old}(void);"] * 6 + [f"static void {old}(void);",
                           f"typedef void {old}(void);", "", f"void {old}(s32) {{ }}"])
    decls = [f"void {c}(void);" for c in others if c != "if"]
    body = "".join(f"    {c}(a);\n" for c in calls)
    if rng.random() < .1:
        body += f"    fp = {old};\n"
    if rng.random() < .1:
        body = "    s32 " + rng.choice([old, new]) + ";\n" + body
    src = decl_old + "\n" + "\n".join(decls) + f"\nvoid fn(s32 a)\n{{\n{body}}}\n"
    if rng.random() < .15:
        src = f"#define CALL {rng.choice([old, new])}\n" + src
    header = rng.choice(["", "", f"#define X {old}\n", f"extern void {new}(void);", "/* x */"])
    targets = [new] * rng.choice([n_old] * 6 + [1, 2]) + [c for c in others if rng.random() < .9]
    rng.shuffle(targets)
    asm = "".join(rng.choice(["jal %s\n", "jal %s # x\n", "jal %s\nnop\n", "jal %s /* r */\n", "jal  %s"]) % t for t in targets)
    if rng.random() < .08:
        asm += "jalr $t9\n"
    if rng.random() < .1:
        asm += "jal fn\n"
    name = "fn" if rng.random() < .95 else "nope"
    if rng.random() < .05:
        src = src.replace("void fn", "class X; void fn")
    return [src, name, asm, header]


FUNCTIONS = {"callee_name_repairs.variants": variants}
