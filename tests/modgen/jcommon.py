"""Helpers for the wave-3-J generators: mutate a realistic sample so both the firing and the refusing branches occur."""
FUNCTIONS = {}


def mutate(rng, text, swaps=(), rate=.25, p_line=.25):
    """Apply random edits to `text`: each (old, [replacements]) in `swaps` is replaced with probability `rate`; occasionally a
    line is dropped, duplicated or has its whitespace changed."""
    for old, news in swaps:
        if old in text and rng.random() < rate:
            text = text.replace(old, rng.choice(news), 1 if rng.random() < .7 else -1)
    lines = text.split("\n")
    if lines and rng.random() < p_line:
        op = rng.choice(["drop", "dup", "space", "swap"])
        i = rng.randrange(len(lines))
        if op == "drop":
            del lines[i]
        elif op == "dup":
            lines.insert(i, lines[i])
        elif op == "space":
            lines[i] = rng.choice(["  ", "\t", ""]) + lines[i].replace(" ", rng.choice(["  ", " ", "\n"]), 1)
        elif len(lines) > 1:
            j = rng.randrange(len(lines))
            lines[i], lines[j] = lines[j], lines[i]
    return "\n".join(lines)


def pick(rng, *options):
    return rng.choice(options)
