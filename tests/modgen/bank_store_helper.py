"""Generators for bank_store_helper (tests/module_diff.py): `if (bank != K) { banks[bank][row][i] = E; } else { fallback[row][i] = E; }`
statements at least twice (either arm first, braces or not), with common masks, shifts and shapes that break the pattern."""

VALUES = ["(value >> 7) & 0x7F", "value & 0x7F", "value & 0x3f", "v", "(value >> 7)", "((value >> 7)) & 0x7F", "value", "x & 7"]


def stmt(rng, base):
    banked, fb, key = base[:3]
    op = rng.choice(["!="] * 3 + ["=="])
    rows = rng.choice([["row", "cc & 0x1F"], ["row", "(cc & 0x1F) | 0x20"], ["cc"], ["row", "cc"], ["a", "b", "c"]]) if rng.random() < .08 else base[4]
    val = base[3] if rng.random() < .9 else rng.choice(VALUES)
    idx = "".join(f"[{r}]" for r in rows)
    bi = f"{banked}[{rng.choice(['bank'] * 8 + [' bank ', 'other'])}]{idx if rng.random() > .05 else idx[:-1]}"
    pi = f"{fb}{idx}"
    arm_b, arm_p = f"{bi} = {val};", f"{pi} = {val};"
    if rng.random() < .03:
        arm_p = f"{pi} += {val};"
    if rng.random() < .03:
        arm_b = f"{bi} == {val};"
    first, second = (arm_b, arm_p) if op == "!=" else (arm_p, arm_b)
    if rng.random() < .1:
        first, second = second, first
    if rng.random() < .75:
        arms = f"{{ {first} }} else {{ {second} }}"
    else:
        arms = f"{first} else {second}"
    return f"if (bank {op} {key}) {arms}"


def args(rng):
    base = ("banks", "fallback", rng.choice(["0xFF", "255", "0x80"]), rng.choice(VALUES),
            rng.choice([["row", "cc & 0x1F"], ["row", "cc"], ["cc"], ["a", "b", "c"]]))
    n = rng.randint(1, 4)
    stmts = []
    for _ in range(n):
        b = base if rng.random() < .85 else ("tab2", "fallback", base[2], base[3], base[4])
        stmts.append("  " + stmt(rng, b))
    if rng.random() < .1:
        stmts.append("  store_by_bank(1, 2, 3);")
    src = f"void put(u8 cc, u8 row, u8 bank, u16 value)\n{{\n" + "\n".join(stmts) + "\n}\n"
    if rng.random() < .05:
        src = "#define K 1\n" + src
    return [src, "put" if rng.random() < .95 else "g"]


FUNCTIONS = {"bank_store_helper.variants": args}
