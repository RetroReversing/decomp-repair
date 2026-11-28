"""Generators for call_argument_in_place (tests/module_diff.py): calls whose argument reads a dying local, and known-zero last arguments."""


def args(rng):
    lines = []
    for _ in range(rng.randint(1, 3)):
        k = rng.random()
        if k < .5:
            argx = rng.choice(["ALIGN16(limit)", "limit + 4", "(u8)limit", "limit", "foo(limit)", "limit++", "MAX(limit, 3)", "(limit) * 2", "x = limit"])
            call = rng.choice(["func", "bar"])
            first = rng.choice(["head", "limit", "0"])
            lines.append(f"    {call}({first}, {argx});")
        elif k < .75:
            cond = rng.choice(["rank != 0", "rank == 0", "rank", "rank != 0", "other"])
            a1, a2 = rng.choice([("rank", "rank"), ("rank", "other"), ("x", "rank")])
            pre = rng.choice(["", "        rank = 1;\n", "        rank += 2;\n"])
            else_ = rng.choice([f"{pre}        sprintf(out, fmtNone, {a2});", f"        sprintf(out, fmtNone);"])
            lines.append(f"    if ({cond}) {{\n        sprintf(out, fmtRank, {a1});\n    }} else {{\n{else_}\n    }}")
        elif k < .9:
            lines.append(f"    while (n--) {{\n        func(head, ALIGN16(limit));\n    }}")
        else:
            lines.append(rng.choice(["    goto done;", "    limit = 3;", "    use(&limit);", "    end:", "    func(a, b, rank);"]))
    decls = [f"    {rng.choice(['s32', 'int', 'u8', 'unsigned int', 'float'])} {v};" for v in ("limit", "rank", "n") if rng.random() < .9]
    src = "void f(void) {\n" + "\n".join(decls + lines) + "\n}\n"
    return [src, "f" if rng.random() < .95 else "zz"]


FUNCTIONS = {"call_argument_in_place.variants": args}
