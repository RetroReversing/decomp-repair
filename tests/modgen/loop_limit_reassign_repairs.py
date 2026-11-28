"""Generators for loop_limit_reassign_repairs (tests/module_diff.py): do { } while loops with an invariant arithmetic limit."""
from . import common


def loop(rng, i):
    cur = rng.choice(["p", "cursor", "i"])
    base = rng.choice(["base", "start", cur if rng.random() < .1 else "q"])
    limit = rng.choice(["arg1 + n * 8", "n * 8", "n << 2", "arg1 + 4", "n", "m[0] * 2", "f(n) + 1", "(u32) n * 8", "n - -x", "&n + 1", "n++ * 2", "sizeof(n) + n", "a ? b : c", "k * 2"])
    op = rng.choice(["<", "<", "<=", ">", ">=", "==", "!="])
    side = rng.choice([cur, f"(u32) {cur}", f"(s32) {cur}", f"(u32) {cur} - (u32) {base}", f"((u32) {cur} - (u32) {base})", f"({cur} + 1)", f"(unsigned int) ({cur}) - (int) {base}", f"{cur}[0]"])
    cond = rng.choice([f"{side} {op} {limit}", f"{side} {op} {limit}", f"{side} < {limit} && c", f"{side} <= {limit}"])
    body = rng.choice([f"        {cur} += 1;\n", f"        {cur} += 8;\n        n = 3;\n" if rng.random() < .3 else f"        {cur} += 8;\n", f"        {cur}++;\n        g(&k);\n", f"        {cur} = h({cur});\n        base = 1;\n"])
    tail = rng.choice([";", ";", " ;", ""])
    indent = rng.choice(["    ", "    ", "\t", ""])
    if rng.random() < .5:
        return f"{indent}do {{\n{body}{indent}}} while ({cond}){tail}\n"
    return f"    do {{\n{body}    }} while ({cond}){tail}\n"


def args(rng):
    name = rng.choice(["func_80001000", "f"])
    n = rng.choice([1, 1, 1, 2, 3])
    loops = "".join(loop(rng, i) + rng.choice(["", "    g();\n"]) for i in range(n))
    decl = rng.choice(["", "    u32 x;\n", "    s32 __repair_loop_limit_junk;\n"])
    src = f"void {name}(s32 arg1, s32 n) {{\n{decl}{loops}}}\n"
    if rng.random() < .03:
        src = src.replace("arg1", "__repair_loop_limit", 1)
    return [src, name if rng.random() < .95 else "other", ""]


FUNCTIONS = {"loop_limit_reassign_repairs.variants": args}
