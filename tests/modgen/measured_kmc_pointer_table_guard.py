"""Generators for measured_kmc_pointer_table_guard (tests/module_diff.py): the signed-guard pointer-stride shape, varied."""
NAMES = ["func_80001000", "f"]


def rows(rng, sym, mutate):
    target = ["andi $v0, $v1, 7", "slti $v0, $v0, 5", "sll $v0, $v0, 2", f"lui $at, %hi({sym})",
              "addu $at, $at, $v0", f"sw $s0, %lo({sym})($at)"]
    if mutate:
        target = [t if rng.random() > .08 else "nop" for t in target]
    out = [[" ", "nop", "nop"] for _ in range(rng.randint(40, 70))]
    first = [" ", target[0] if rng.random() < .97 else "andi $v0, $v1, 3", target[0]]
    k = rng.randint(0, len(out))
    out[k:k] = [first, [" ", target[1], target[1]]]
    k = rng.randint(0, len(out))
    out[k:k] = [[" ", t, t] for t in target[2:]]
    if rng.random() < .93:
        out.insert(rng.randint(0, len(out)), ["r", "slti $v0, $v0, 5", "sltiu $v0, $v0, 0x5"])
    if rng.random() < .93:
        out.insert(rng.randint(0, len(out)), ["r", "sll $v0, $v0, 2", "sll $v0, $v0, 0x4"])
    if rng.random() < .1:
        out = out[:rng.choice([10, 30, 90])]
    return out


def variants(rng):
    name = rng.choice(NAMES)
    sym = rng.choice(["D_80001000", "gTable"])
    local = rng.choice(["temp_v0", "var_a1"])
    value = rng.choice(["arg0", "obj"])
    index = rng.choice(["idx", "arg1", local])
    decls = f"extern M2C_UNK {sym};\n" if rng.random() < .95 else ""
    sig = f"void {name}(void *{value})" if rng.random() < .95 else f"void {name}(int {value})"
    u = "u16" if rng.random() < .95 else "u8"
    field = f"{local} = M2C_FIELD({value}, u16 *, 4);" if rng.random() < .95 else f"{local} = 1;"
    vol = "  volatile int z;\n" if rng.random() < .04 else ""
    cond = f"if (((({local} & 7) < 5)" if False else f"if ((({local} & 7) < 5))"
    store = f"*(&{sym} + (({index} & 0xFFFF) * 0x64)) = {value};"
    parts = [f"  {cond}\n  {{\n    x = 1;\n  }}", f"  {store}"]
    if rng.random() < .08:
        parts.reverse()
    source = f"{decls}{sig}\n{{\n  {u} {local};\n{vol}  {field}\n" + "\n".join(parts) + "\n}\n"
    return [source, name if rng.random() < .97 else "zz", "", rows(rng, sym if rng.random() < .96 else "other", rng.random() < .3)]


FUNCTIONS = {"measured_kmc_pointer_table_guard.variants": variants}
