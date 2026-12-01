"""Generators for implied_loop_guard (tests/module_diff.py): an `if` that only repeats the first test of the loop it holds
(`for`, or `do { } while` with the start inside or before the guard)."""

GUARDS = ["i < 9"] * 8 + [ "(u32) i < 9U", "9 > i", "i <= 9", "i < 8", "ready", "i < 0x9", "(s32) i < (s32) 9", "i != 9"]
TESTS = ["j > i"] * 8 + [ "i < j", "j >= i", "j > (s32) i", "(j) > (i)", "j > 9"]
STEPS = ["j--;"] * 8 + [ "j -= 1;", "--j;", "j++;", "j += 2;", "k--;"]
BODIES = ["table[j] = table[j - 1];", "table[j] = 0;", "if (table[j]) continue;", "use(j);", "a++;\n            b++;"]


def args(rng):
    kind = rng.choice(["for", "do_in", "do_out", "do_out", "do_in"])
    guard = rng.choice(GUARDS)
    test = rng.choice(TESTS)
    step = rng.choice(STEPS)
    start = rng.choice(["9", "9", "9", "9U", "0x9", "10"])
    body = rng.choice(BODIES)
    after = rng.choice(["", "", "", "    use(j);\n", "    stop();\n"])
    inner_after = rng.choice(["", "", "", "        stop();\n"])
    els = rng.choice(["", "", "", " else { stop(); }"])
    decl = "    u16 j;\n" + rng.choice(["", "", "    u16 k;\n"])
    if kind == "for":
        loop = f"        for (j = {start}; {test}; {step[:-1]}) {{\n            {body}\n        }}\n"
        text = f"    if ({guard}) {{\n{loop}{inner_after}    }}{els}\n"
    elif kind == "do_in":
        text = (f"    if ({guard}) {{\n        j = {start};\n        do {{\n            {body}\n            {step}\n"
                f"        }} while ({test});\n{inner_after}    }}{els}\n")
    else:
        pre = rng.choice([f"    j = {start};\n"] * 4 + ["    a = 1; j = %s;\n" % start, "    x = 1;\n"])
        text = (f"{pre}    if ({guard}) {{\n        do {{\n            {body}\n            {step}\n"
                f"        }} while ({test});\n{inner_after}    }}{els}\n")
    src = f"void shift(u16 i)\n{{\n{decl}{text}{after}}}\n"
    return [src, rng.choice(["shift"] * 19 + ["g"])]


FUNCTIONS = {"implied_loop_guard.variants": args}
