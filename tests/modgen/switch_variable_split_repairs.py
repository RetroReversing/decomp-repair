"""Generators for switch_variable_split_repairs (tests/module_diff.py): a variable used before a switch and set inside it, with uses after, keywords, registers."""

VARS = ["v", "x", "state", "return", "i"]


def source(rng, name):
    v = rng.choice(VARS[:4] + ["v"] * 4)
    kind = rng.choice(["s32", "int", "u8 *", "register int", "unsigned  int", "struct Foo *", "return int", "const s32"])
    pre = rng.choice([f"    {v} = 1;", f"    foo({v});", f"    {v} += 2;", "    bar();", f"    x = {v};"])
    arms = []
    for k in range(rng.randint(1, 3)):
        use = rng.choice([f"{v} = {k};", f"{v} == 3;", f"x = {v};", f"{v}->{v} = 1;", f"s.{v} = 2;", f"{v} = {v} + 1;", "y = 1;"])
        arms.append(f"    case {k}:\n        {use}\n        break;")
    after = rng.choice(["", "", f"    use({v});", "    done();"])
    brace = rng.choice([" {", "\n    {", ""])
    head = rng.choice(["switch (a)", "switch(a)", "switch (a) /* c */", "switch (f(a))"])
    decl = f"    {kind} {v};" if rng.random() < .93 else ""
    return f"void {name}(int a) {{\n{decl}\n{pre}\n    {head}{brace}\n" + "\n".join(arms) + f"\n    }}\n{after}\n}}\n"


def args(rng):
    name = rng.choice(["f"] * 9 + ["Foo::bar"])
    return [source(rng, name if rng.random() < .95 else "g"), name]


FUNCTIONS = {"switch_variable_split_repairs.variants": args}
