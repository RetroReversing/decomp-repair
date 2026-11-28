"""Generators for member_test_loop: `v = P->f; i = 0; while (i <= v) { ...; ++i; v = P->f; }` with stores, breaks and sign tests in the body."""


def args(rng):
    name = rng.choice(["f"] * 12 + ["g"])
    v, i, p, fld = rng.choice([("sel", "i", "w", "selected"), ("v", "n", "p", "f"), ("a", "b", "c", "d")])
    op = rng.choice(["<=", "<", "<="])
    spacing = rng.choice(["->", " -> ", "->"])
    mem = f"{p}{spacing}{fld}"
    mem2 = mem if rng.random() < .9 else f"{p}->{fld}"
    stmts = []
    for _ in range(rng.randint(0, 3)):
        stmts.append(rng.choice([f"use({v});", f"x = {v} + 1;", f"{v} = 3;", f"{i} = {i} + 2;", f"{p}->{fld} = 5;", f"{p}->{fld}++;",
                                 f"if (x < 0) {{ a(); }} else {{ b(); }}", f"if (x >= 0) y(); else z();", f"if (t < 0) {{ {p}->{fld} = 1; break; }} else {{ q(); }}",
                                 f"if (c) {{ {p}->{fld} = 2; }}", "break;", f"foo({p}->{fld});", f"{p}.{v} = 2;", f"s.{v} = 1;", f"other->{v};"]))
    step = rng.choice([f"++{i};", f"{i}++;", f"{i} ++ ;", f"{i} += 1;"])
    body = "\n        ".join(stmts + [step, f"{v} = {mem2};"])
    wrap = rng.choice(["", "", "{ "])
    close = " }" if wrap else ""
    after = rng.choice(["", "", f"use({v});", f"{v} = 0;"])
    decl = rng.choice([f"    u8 {v};\n    s32 {i};\n", ""])
    pre = rng.choice(["", "    stuff();\n"])
    src = f"void {name}(W *{p}) {{\n{decl}{pre}    {v} = {mem};\n    {i} = 0;\n    {wrap}while ({i} {op} {v}) {{\n        {body}\n    }}{close}\n    {after}\n}}\n"
    if rng.random() < .05:
        src = src.replace("while", "volatile; while", 1)
    return [src, name if rng.random() < .95 else "h"]


FUNCTIONS = {"member_test_loop.variants": args}
