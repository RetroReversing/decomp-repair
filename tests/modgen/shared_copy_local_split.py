"""Generators for shared_copy_local_split (tests/module_diff.py): a local copied from a different call result in each arm."""


def args(rng):
    n = rng.randint(1, 4)
    local = rng.choice(["var_s4", "v", "x"])
    temps = [f"temp_v0_{i}" for i in range(n)]
    lines = ["void draw(void *arg0, void *arg1, s32 mode)", "{", f"  s32 {local};"] if rng.random() < .85 else ["void draw(void *arg0, void *arg1, s32 mode)", "{"]
    for t in temps:
        if rng.random() < .9:
            lines.append(f"  s32 {t};")

    def arm(i, depth):
        pad = "  " * depth
        t = temps[i]
        out = [f"{pad}{t} = {rng.choice(['find', 'get', 'g'])}(arg0, {i});"]
        if rng.random() < .1:
            out.append(f"{pad}{t} = find(arg0, 9);")
        if rng.random() < .93:
            out.append(f"{pad}{local} = {t};")
        if rng.random() < .1:
            out.append(f"{pad}{local} = arg1 + 1;")
        out.append(f"{pad}use(arg0, {local}, arg1);")
        if rng.random() < .15:
            out.append(f"{pad}{local} == 2;")
        return out
    for i in range(n):
        lines.append(f"  if (mode == {i}) {{")
        lines += arm(i, 2)
        lines.append("  }")
        if rng.random() < .15:
            lines.append(f"  use(arg0, {local}, arg1);")
    if rng.random() < .1:
        lines.insert(3, "#define Q 1")
    if rng.random() < .05:
        lines.insert(4, "  asm(\"nop\");")
    lines.append("}")
    if rng.random() < .3:
        lines = [l.replace("  if (mode", "  if (mode") for l in lines]
    return ["\n".join(lines) + "\n", rng.choice(["draw"] * 30 + ["none"])]


FUNCTIONS = {"shared_copy_local_split.variants": args}
