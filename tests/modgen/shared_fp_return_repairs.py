"""Generators for shared_fp_return_repairs (tests/module_diff.py): a shared `flag = a < b;` ... `end: return flag ? 1 : 0;` ending."""


def cmp(rng):
    if rng.random() < .85:
        return rng.choice(["a < b", "a >= b", "(a < b)", "((a) <= (b))", "a > 1.5f", "a>b", "a <b", "(f32) a < b", "((a < b))"])
    return rng.choice(["a < b", "a >= b", "(a < b)", "((a) <= (b))", "a < b ? 1 : 0", "a == b", "a < b && c", "a << 2", "a > 1.5f", "(a < b) | c",
                       "f(a) < b", "x[1] > 2", "a < b, c", "a = b", "(f32) a < b", "((a < b))", "a>b", "a <b"])


def source(rng, name):
    n = rng.choice([2, 3, 3, 4, 5, 6, 2, 3, 7, 1])
    flag, label = rng.choice([("flag", "end"), ("ret", "done"), ("r", "out")])
    lines = []
    for k in range(n):
        last = k == n - 1
        c = rng.choice(["a < 1", "b > 2", "a == b", "c"])
        e = cmp(rng)
        if last:
            lines.append(f"    {flag} = {e};")
        else:
            body = f"{flag} = {e}; goto {label};"
            lines.append(rng.choice([f"    if ({c}) {{ {body} }}", f"    if ({c}) {{\n        {body}\n    }}", f"    {body}" if k == 0 else f"    if ({c}) {{ {body} }}"]))
    decl = rng.choice([f"    s32 {flag};"] * 6 + [f"    int {flag};", f"    u8 {flag};", ""])
    end = rng.choice([f"{label}: return {flag} ? 1 : 0;"] * 4 + [f"{label}: return ({flag}) ? (1) : (0);", f"{label}: return {flag} ? 0 : 1;", f"{label}: return {flag};"])
    tail = rng.choice(["", "", "", "", f"    {flag} = 0;\n"])
    mid = rng.choice(["", "", "", "", "    c = 0;\n"])
    return f"s32 {name}(f32 a, f32 b, s32 c) {{\n{decl}\n" + "\n".join(lines) + f"\n{mid}{tail}{end}\n}}\n"


def args(rng):
    hdr = rng.choice(["", "", "", "", "", "", "", "#define end 1\n", "s32 __repair_fp_yes;", "#define flag 3\n"])
    return [source(rng, "f"), rng.choice(["f"] * 19 + ["g"]), hdr]


FUNCTIONS = {"shared_fp_return_repairs.variants": args}
