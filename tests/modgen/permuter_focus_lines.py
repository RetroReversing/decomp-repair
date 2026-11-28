"""Generators for permuter_focus_lines (tests/module_diff.py): lines_in_unit, which runs line_map (difflib alignment)."""
LINES = ["int x = 1;", "x += y;", "if (x) {", "}", "return x;", "foo(a, b);", "for (;;) {", "// note", "#define A 1", "  y = x * 2;",
         "s32 func(void) {", "x = y;", "\tz = 3;", "a[0] = b;", "{", "}"]


def lines_in_unit(rng):
    original = [rng.choice(LINES) for _ in range(rng.randint(0, 14))]
    final = []
    for line in original:
        r = rng.random()
        if r < .1:
            continue                       # dropped (comment/directive)
        if r < .2:
            final.append(rng.choice(LINES))  # replaced
        elif r < .3:
            final.append(line + " ")        # whitespace only
            final.append(rng.choice(LINES))  # plus inserted
        elif r < .35:
            final.append(" ".join(line))   # spaced out: differs
        else:
            final.append(line)
        if rng.random() < .1:
            final.append("")
    if rng.random() < .1:
        rng.shuffle(final)
    sep = rng.choice(["\n", "\n", "\n\n", "\r\n", "\n  "])
    original_text, final_text = "\n".join(original), sep.join(final)
    if rng.random() < .1:
        original_text += "\n\n"
    focus = list(range(rng.randint(-1, 2), len(original) + rng.randint(1, 4)))
    if rng.random() < .5:
        focus = rng.sample(focus, rng.randint(0, len(focus))) if focus else focus
    return [focus, original_text, final_text, rng.randint(-3, 100)]


FUNCTIONS = {"permuter_focus_lines.lines_in_unit": lines_in_unit}
