"""Generators for call_arg_result_hoist (tests/module_diff.py): m2c calls whose last argument is a nested call's result with arithmetic."""

PLAIN = ["arg0 + 0xD4", "&tab", "0x78", "0", "1", "0xFF", "0xBD", "0xFA", "x", "(u8) y", "a[1]"]
HOIST = ["(rnd(8) + 0x26) & 0xFF", "rnd(8) - 3", "(rnd(8) + 0x26) & 255u", "rnd(i++)", "rnd(8)", "(rnd(a, b) + 1) & 0xFFFFFFFF", "((g(1) + 2)) & 0xFF",
         "(rnd(x = 1) + 2) & 0xFF", "(rnd(8) + 0x26) & 0377", "rnd(8) + 0x26 & 0xFF", "(rnd(8) * 2) & 0xFF", "(rnd(8) == 2)", "(rnd(8) + 1)"]


def stmt(rng):
    n = rng.choice([2, 3, 4, 5, 6, 6, 8, 11])
    args = [rng.choice(PLAIN) for _ in range(n - 1)]
    last = rng.choice(HOIST)
    if rng.random() < .25:
        args.insert(rng.randrange(len(args) + 1), rng.choice(HOIST))
    args.append(last)
    call = rng.choice(["big", "big", "show", "if", "return big"]) + "(" + ", ".join(args) + ")"
    lhs = rng.choice(["", "", "*(s32 *) ((s8 *) v0 + 0x14) = ", "x = ", "y == "]) if not call.startswith("return") else ""
    return lhs + call + ";"


def args(rng):
    lines = ["    void *v0;"] + (["    s32 t;"] if rng.random() < .1 else []) + [""]
    for _ in range(rng.randint(1, 3)):
        s = stmt(rng)
        lines.append("    " + s)
        if rng.random() < .3:
            lines.append("    if (c) {\n        " + stmt(rng) + "\n    }")
    if rng.random() < .15:
        lines.insert(1, "    s32 arg1;")
    src = "void f(s32 arg0) {\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .03:
        src = src.replace("{\n", "{\n#if 0\n", 1)
    return [src, rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"call_arg_result_hoist.variants": args}
