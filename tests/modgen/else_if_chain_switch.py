"""Generators for else_if_chain_switch (tests/module_diff.py): braceless `else if` chains with a range arm repeating the default."""


def arm(rng, text, block):
    return "{ " + text + " }" if block else text


def args(rng):
    var = rng.choice(["arg2", "x", "kind"])
    limit = rng.choice([2, 2, 3, 1, 0, 5, 6, -1, "0x2"])
    values = rng.sample([1, 2, 3, 4, 0, 7, 10, 16, -3, "0x3", 5], rng.randint(1, 4))
    default = rng.choice(["v = D;", "v = D(1);", "v = 9;"])
    block = rng.random() < .5
    pieces = []
    first = rng.choice(values)
    chain = [("==", first, f"v = A{first};")]
    chain.append(("<", limit, default if rng.random() < .85 else "v = other;"))
    for value in values:
        if value != first:
            chain.append(("==", value, f"v = B{str(value).replace('-', 'm')};"))
    if rng.random() < .15:
        rng.shuffle(chain)
    text = ""
    for i, (op, value, body) in enumerate(chain):
        head = f"if ({var} {op} {value}{rng.choice(['', 'u', ' '])})" if rng.random() < .97 else f"if ({var}{op}{value})"
        text += ("else " if i else "") + head + " " + arm(rng, body, block or rng.random() < .1) + "\n    "
    text += "else " + arm(rng, default, block) + "\n"
    if rng.random() < .1:
        text = text.replace("else if", "else  if", 1)
    if rng.random() < .08:
        text = text.replace("v = A", "break; v = A", 1)
    if rng.random() < .05:
        text = text.replace("arg2", "arg3", 1)
    src = f"int f(int {var}, int v)\n{{\n    {text}    return v;\n}}\n"
    if rng.random() < .1:
        src = "/* c */\n" + src
    return [src, rng.choice(["f"] * 12 + ["g"])]


FUNCTIONS = {"else_if_chain_switch.variants": args}
