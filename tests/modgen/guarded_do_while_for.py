"""Generators for guarded_do_while_for (tests/module_diff.py): `if (n != 0) { [j = A;] do { BODY i += 1; [j += K;] } while (i < n); TAIL } else { TAIL }`."""


def args(rng):
    name = rng.choice(["f"] * 9 + ["a::b"])
    n = rng.choice(["n", "count"])
    guard = rng.choice([f"{n} != 0", f"{n} != 0U", f"{n} > 0", f"0 < {n}", f"{n} >= 0", f"{n}!=0"] * 2 + [f"{n} != 0"] * 4)
    i = rng.choice(["i", "idx"])
    second = rng.choice(["", "", "off", "p"])
    init = f"{second} = {rng.choice(['0', 'base + 4', 'q'])};\n        " if second else ""
    step = rng.choice([f"{i} += 1;", f"{i}++;", f"++{i};"] * 3 + [f"{i} += 2;", f"{i} = 1;"])
    k = rng.choice(["0x1A0", "4", "8u", "stride"])
    extra = f" {second} += {k};" if second and rng.random() < .9 else ""
    body = rng.choice(["work(i);", "x = 1;\n            y = 2;", "x = 1;", "work(i);", "a[i] = 0;", "if (z) { continue; }", "i = 3;"])
    tail = rng.choice(["", "r = 0;", "r = 0;\n        s = 1;", "done();"])
    other = tail if rng.random() < .92 else "r = 1;"
    brk = rng.choice(["", "", " break;"])
    cond_var = i if rng.random() < .95 else "j"
    loop = f"{init}do {{\n            {body} {step}{extra}\n        }} while ({cond_var} < {n});"
    pre = rng.choice([f"{i} = 0;\n    ", f"{i} = 0; ", f"{i} = 0;\n    "] * 2 + [f"{i} = 0;\n    use({i});\n    ", ""])
    el = f" else {{ {other}{brk} }}" if rng.random() < .85 else ""
    src = f"void {name}(void) {{\n    {pre}if ({guard}) {{\n        {loop}\n        {tail}\n    }}{el}\n    end();\n}}\n"
    if rng.random() < .1:
        src = src.replace("end();\n}", "end();\n    " + i + " = 0;\n}")
    return [src, name if rng.random() < .95 else "zz"]


FUNCTIONS = {"guarded_do_while_for.variants": args}
