"""Generators for stored_pointer_read_repairs (tests/module_diff.py): `P = &S;` followed by direct reads of S."""


def variants(rng):
    p, s = rng.choice([("D_80102F40", "D_800BF680"), ("ptr", "sym"), ("a", "b"), ("a", "a")])
    lines = []
    for _ in range(rng.randint(1, 3)):
        lines.append(rng.choice([f"    {p} = &{s};", f"  {p}=&{s} ;", f"    {p} = & {s};", f"    x = {p} = &{s};", f"    {p} = {s};", f"    {p} = &{s}.f;"]))
        for _ in range(rng.randint(0, 5)):
            lines.append(rng.choice([f"    if ({s} != 0) {{", f"    y = {s} + 1;", f"    z = *{s};", f"    z = a.{s};", f"    z = b->{s};", f"    q = &{s};",
                                     f"    {s} = 3;", f"    {p} += 4;", f"    {s}++;", f"    --{p};", f"    call({s});", f"    while ({s} < 3) {{", f"    if ({p}) {{",
                                     f"    {s}[2] = 1;", "    }", f"    r = {s} * {p};", f"    // {s}", f"    t = \"{s}\";", f"    {s} == 1;", f"    {s} >= 2;", f"    sizeof({s});"]))
    src = "void fn(void)\n{\n" + "\n".join(lines) + "\n}\n"
    if rng.random() < .1:
        src = "void fn(void);\n" + src
    return [src, "fn" if rng.random() < .95 else "nope"]


FUNCTIONS = {"stored_pointer_read_repairs.variants": variants}
