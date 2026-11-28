"""Generators for join_copy_arm_anchor (tests/module_diff.py): a switch's two join labels in front of a copy, arms with flag stores before early-return guards."""


def arm(rng, k, force, ready, second, first):
    jump = rng.choice([second, second, first])
    store = f"{force} = {rng.choice(['1', '0', '-1', '0x10', 'n'])};"
    guard = rng.choice([f"if (!{ready}) {{ return; }}", f"if (!{ready}) return;", f"if ({ready}) {{ return; }} else {{ x = 1; }}", f"if (f({force})) {{ return; }}", f"if (g) {{ x = 2; }}"])
    parts = [store, guard] if rng.random() < .8 else [guard, store]
    sep = rng.choice([" ", "\n        "])
    return f"        case {k}: " + sep.join(parts) + f" goto {jump};"


def args(rng):
    force, near, ready, first, second = "force", "near", "ready", rng.choice(["joined", "j1"]), rng.choice(["check", "j2"])
    decls = [f"    {rng.choice(['s32', 'int', 'u8', 'register int', 'volatile int', 'float'])} {v};" for v in (force, near, ready) if rng.random() < .93]
    arms = [arm(rng, k, force, ready, second, first) for k in rng.sample([1, 2, 3, 4], rng.randint(1, 3))]
    if rng.random() < .15:
        arms.append(f"        case 7: if (z) goto {second}; break;")
    dst, src = (near, force) if rng.random() < .9 else rng.choice([(force, force), (near, "other"), ("sp1", near)])
    join = f"    {first}:\n    {second}:\n    {dst} = {src};\n" if rng.random() < .93 else f"    {first}:\n    foo();\n    {second}:\n    {dst} = {src};\n"
    if rng.random() < .1:
        join = join.replace(":\n    near", ": near", 1)
    tail = "    if (!near) { return; }\n"
    src_ = "void f(int n) {\n" + "\n".join(decls) + "\n    switch (n) {\n" + "\n".join(arms) + "\n    }\n" + join + tail + "}\n"
    if rng.random() < .1:
        src_ = src_.replace("goto", "if (c) goto", 1)
    return [src_, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"join_copy_arm_anchor.variants": args}
