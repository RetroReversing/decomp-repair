"""Generators for live_return_address_repairs (tests/module_diff.py): drafts that store a placeholder or the entry caller
into an extern D_ global, and the target's lui/sw $ra listing."""


def asm(rng, addr=0x800B2000, call=False):
    rows = []
    pc = 0x80001000
    if call:
        rows.append((pc, 0x0C000400)); pc += 4
        rows.append((pc, 0)); pc += 4
    rows.append((pc, 0x3C010000 | (addr >> 16))); pc += 4
    rows.append((pc, 0xAC3F0000 | (addr & 0xFFFF))); pc += 4
    return "\n".join("/* %X %08X %08X */ x" % (i * 4, p, w) for i, (p, w) in enumerate(rows))


def source(rng):
    ty = rng.choice(["int", "int", "void *", "short", "unsigned int", "s32"])
    decl = rng.choice(["extern %s D_800B2000;", "extern %s D_800B2000;", "extern %s D_800B2004;", "extern %s a, D_800B2000, b;", "extern %s D_800B2000;"]) % ty
    local = rng.choice(["int unknown;", "void *unknown;", "volatile int unknown;", "int unknown = 1;", "unsigned int unknown;"])
    use = rng.choice(["D_800B2000 = unknown;", "do { D_800B2000 = unknown; } while(0);", "D_800B2000 = unknown;", "D_800B2004 = unknown;"])
    entry = rng.choice(["", "D_800B2000 = __builtin_return_address(0);", "D_800B2000 = (int)__builtin_return_address( 0 );",
                        "do { D_800B2000 = __builtin_return_address(0); } while (0);", "D_800B2000 = __builtin_mips_live_return_address();",
                        "D_800B2000 = (s32)__builtin_mips_live_return_address();"])
    extra = rng.choice(["", "int result = 0; int one = 1; result = call(one);", "unsigned int one = 1; call(one);", "#define X 1", "asm(\"\");"])
    head = rng.choice(["", "#define D_800B2000 7\n"]) if rng.random() < .1 else ""
    return f"{head}{decl}\nint f(void) {{\n  {local}\n  {extra}\n  {use}\n  {entry}\n  return 0;\n}}\n"


def args(rng):
    s = source(rng)
    return [s, rng.choice(["f"] * 9 + ["g"]), rng.choice(["mips"] * 9 + ["", "arm"]),
            asm(rng, rng.choice([0x800B2000, 0x800B2000, 0x800B2004]), rng.random() < .5) if rng.random() < .9 else "",
            rng.choice(["", "", "typedef int s32;", "#define s32 short", "#define __builtin_return_address 1"])]


def hint_args(rng):
    return [asm(rng, call=rng.random() < .5) if rng.random() < .7 else "", rng.choice(["mips", "mips", "arm", ""])]


FUNCTIONS = {"live_return_address_repairs.variants": args, "live_return_address_repairs.hint": hint_args}
