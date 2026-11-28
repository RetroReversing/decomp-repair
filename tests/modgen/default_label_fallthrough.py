"""Generators for default_label_fallthrough: m2c's `else { default: block_N: V = K; }` at the end of a switch arm."""
NAME = "func_80001234"


def variants(rng):
    val = rng.choice(["0", "0", "1", "-1", "NULL", "0x10", "- 1", "2"])
    tval = val if rng.random() < .85 else rng.choice(["0", "5"])
    labels = "".join(f"            {rng.choice(['block_205', 'block_9', 'loop_1'])}:\n" for _ in range(rng.choice([0, 1, 1, 2])))
    then = []
    if rng.random() < .8:
        then.append("            t = f();")
    then.append(f"            r = {tval};")
    if rng.random() < .3:
        then.append(f"            {rng.choice(['r = 4;', 'r++;', 'r += 1;', 'if (t) {', '{', 'break;', 'return;', 'goto block_9;', 'continue;'])}")
        if then[-1].endswith("{"):
            then.append(f"                r = {tval};\n            }}")
    if rng.random() < .15:
        then.insert(0, f"            r = {tval};")
    if rng.random() < .1:
        then.append(f"            ++r;" if rng.random() < .5 else "            r--;")
    cond = rng.choice(["c > 1", "c", "c != 3"])
    arm_open = rng.choice(["    case 2:", "    case 2:", "    case 2: {", "    case 4:\n    case 5:"])
    close_arm = "    }\n" if arm_open.endswith("{") else ""
    if rng.random() < .1 and not arm_open.endswith("{"):
        close_arm = "    }\n"
    brk = "        break;" if rng.random() < .95 else "        t = 3;"
    src = (f"void {NAME}(s32 c) {{\n    s32 r;\n    s32 t;\n    switch (c) {{\n{arm_open}\n        if ({cond}) {{\n" + "\n".join(then)
           + f"\n        }} else {{\n            default:\n{labels}            r = {val};\n        }}\n{brk}\n{close_arm}"
           + f"    case 3:\n        goto block_205;\n    }}\n}}\n")
    if rng.random() < .05:
        src = src.replace("else {", "else  {  ")
    return [src, NAME if rng.random() < .97 else "zz"]


FUNCTIONS = {"default_label_fallthrough.variants": variants}
