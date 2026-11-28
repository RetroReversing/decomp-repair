"""Generators for ternary_argument_repairs (tests/module_diff.py): m2c's if/else choice used once in the next statement."""


def source(rng):
    var = rng.choice(["var_a2", "v", "tmp", "q"])
    ty = rng.choice(["s32", "u8 *", "void *", "unsigned int", "s16", "f32"])
    decl = rng.choice([f"    {ty} {var};\n"] * 5 + [f"    {ty}   {var} ;\n", f"    {ty} {var}, w;\n", "", f"    {ty} {var} = 0;\n"])
    cond = rng.choice(["2U > i", "i == 0", "(i && j)", "a ? b : c"])
    first = rng.choice(["(&D_8011F160)[i]", "i * 0xC", "g(i)", "x"])
    second = rng.choice(["(i * 0xC) + D_8011F280", "y", "k - 1"])
    other_var = var if rng.random() > .1 else "w"
    els = rng.choice([f"else {{\n        {other_var} = {second};\n    }}"] * 6 + [f"else {var} = {second};", "else {\n        g();\n    }"])
    use = rng.choice([f"g(a, b, {var}, c);", f"{var} = {var} + 1;", f"g({var}, {var});", f"h({var} /* {var} */);", "g(a);",
                      f"r = {var} * 2;", f"g(s->{var}, {var});", f"{{ g({var}); }}"])
    extra = rng.choice(["", "", "", f"    z = {var};\n"])
    indent = rng.choice(["    ", "    ", "\t", ""])
    return ("void f(s32 i) {\n" + decl + f"{indent}if ({cond}) {{\n        {var} = {first};\n    }} {els}\n    {use}\n" + extra + "}"
            + rng.choice(["", "\n"]))


def variants(rng):
    return [source(rng), rng.choice(["f"] * 9 + ["g"])]


FUNCTIONS = {"ternary_argument_repairs.variants": variants}
