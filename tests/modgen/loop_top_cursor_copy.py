"""Generators for loop_top_cursor_copy (tests/module_diff.py): `V = E; for (;;) { ... V = E; ... }` and the `do { ...; V = E; } while (c);` form."""

COPIES = ["pos = cur & 0xFFFF;", "pos = cur & 0xFFFF;", "pos = (cur & 0xFFFF);", "pos = f(cur);", "pos = cur++;", "pos = x;", "pos = pos + 1;", "pos = cur&0xFFFF ;"]


def bodyline(rng):
    return rng.choice(["best = first[pos];", "cur = links[cur].index;", "x += 1;", "continue;", "pos = 3;", "g(pos);", "if (a) { x = 1; }", "while (a) { b--; }",
                       "switch (x) { }", "goto out;", "if ((cur & 0xFFFF) != 0xFFFF) { continue; }", "pos++;", "y = pos;"])


def loop(rng):
    copy = rng.choice(COPIES)
    k = rng.random()
    lead = rng.choice(["    ", "\t", ""])
    head = rng.choice(["for (;;)", "for ( ; ; )", "while (1)", "while ( 1 )", "do"])
    inner = [bodyline(rng) for _ in range(rng.randint(0, 3))]
    second = copy if rng.random() < .9 else rng.choice(COPIES)
    if rng.random() < .5:
        inner.append(second)
    else:
        inner.insert(rng.randint(0, len(inner)), second)
    if rng.random() < .1:
        inner.append(second)
    tail = ""
    if head == "do":
        tail = rng.choice([" while (i < 6);", " while (cur != 0);", " while (0);", " while (pos);", " while ((a + b) * (c));", ""])
    body = "\n".join(f"{lead}    {l}" for l in inner)
    after = rng.choice(["", "", f"\n{lead}y = pos;", f"\n{lead}pos = 1;\n{lead}z = pos;", "\n" + lead + "return pos;"])
    pre = copy if k < .9 else ""
    return f"{lead}{pre}\n{lead}{head} {{\n{body}\n{lead}}}{tail}{after}\n"


def args(rng):
    name = rng.choice(["pick"] * 9 + ["Foo::bar"])
    body = "".join(loop(rng) for _ in range(rng.randint(1, 3)))
    src = f"s32 {name}(s32 limit, u16 cur)\n{{\n  u32 pos;\n  s32 best = -1;\n{body}  return best;\n}}\n"
    return [src, name if rng.random() < .95 else "other", rng.choice(["", "extern int x;"])]


FUNCTIONS = {"loop_top_cursor_copy.variants": args}
