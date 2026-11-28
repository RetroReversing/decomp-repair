"""Generators for delay_slot_duplicate_repairs (tests/module_diff.py): m2c's value computed before an `if` and again at the end of its arm."""


def args(rng):
    ind = "    "
    value = rng.choice(["arg0 * 2", "arg0 + arg1", "arg0 != 0", "(arg0 & 1) == 0", "arg0 << 2", "arg0 < arg1", "arg0 * arg1 + 0x10",
                        "foo(arg0)", "arg0->x", "arg0++", "arg0 - 1", "arg0 >= 3"])
    again = value if rng.random() < .92 else rng.choice(["arg0 * 3", "arg1"])
    cond = rng.choice(["func_8008C1B0() & 0xFF", "arg1 > 3", "arg0 == 1", "flag"])
    arm = [rng.choice(["func_8008C590(arg0);", "x = 1;", "arg1 += 1;", "var_v0 = 0;", "y = var_v0;"]) for _ in range(rng.randint(0, 2))]
    arm_text = "".join(f"{ind}{ind}{a}\n" for a in arm)
    els = f" else {{\n{ind}{ind}x = 2;\n{ind}}}" if rng.random() < .08 else ""
    use = rng.choice([f"{ind}return var_v0;", f"{ind}use(var_v0);\n{ind}use(var_v0);", f"{ind}x = var_v0 + 1;", f"{ind}while (x) {{ x = var_v0; }}", ""])
    hexs = " + 0x10" if rng.random() < .1 else ""
    return [f"s32 f(s32 arg0, s32 arg1) {{\n{ind}s32 var_v0;\n{ind}s32 x;\n{ind}var_v0 = {value};\n{ind}if ({cond}) {{\n{arm_text}{ind}{ind}var_v0 = {again};\n{ind}}}{els}\n{use}\n}}\n",
            rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"delay_slot_duplicate_repairs.variants": args}
