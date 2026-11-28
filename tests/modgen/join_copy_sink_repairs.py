"""Generators for join_copy_sink_repairs: m2c's `if (P) { v = s; if (Q) { BODY; goto L; } } else { L: v = s; }` shape."""


def args(rng):
    ind = rng.choice(["    ", "    ", "\t"])
    copy = rng.choice(["var_v0 = var_s3;", "var_v0 = var_s3;", "v = a;", "x = y + 1;"])
    zero = rng.random() < .25
    early = copy
    late = copy
    pre = ""
    if zero:
        early = "var_v0 = 0;"
        late = "var_v0 = var_s3;"
        pre = f"{ind}var_s3 = 0;\n" if rng.random() < .85 else ""
    elif rng.random() < .08:
        late = rng.choice(["var_v0 =  var_s3;", "var_v0 = other;"])
    P = rng.choice(["P != NULL", "a", "a || b", "a ? b : c", "(a) && (b)", ""])
    Q = rng.choice(["Q != NULL", "q == 1", "x || y", "f(1) ? 2 : 3"])
    label = rng.choice(["block_9", "L1"])
    body = rng.choice(["foo();", "foo();\n" + ind * 3 + "bar();", ""])
    jumps = rng.choice([f"goto {label};"] * 9 + [f"goto other;"])
    extra = f"{ind}if (z) {{ goto {label}; }}\n" if rng.random() < .1 else ""
    tail = rng.choice(["", " " + "z = 1;"])
    src = (f"void func_80001(void) {{\n{pre}{ind}if ({P}) {{\n{ind*2}{early}\n{ind*2}if ({Q}) {{\n{ind*3}{body}\n{ind*3}{jumps}\n{ind*2}}}\n"
           f"{ind}}} else {{\n{label}:\n{ind*2}{late}{tail}\n{ind}}}\n{extra}{ind}if (var_v0 == 0) {{ end(); }}\n}}\n")
    if rng.random() < .1:
        src = src.replace("} else {", "}", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"join_copy_sink_repairs.variants": args}
