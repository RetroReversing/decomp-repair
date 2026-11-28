"""Generators for cursor_advance_first: interpreter arms reading `p[k]`/`*p` and then stepping the cursor `p += N;`."""


def args(rng):
    ind = "    "
    arms = []
    for _ in range(rng.randint(1, 3)):
        reads = []
        for k in range(rng.randint(1, 3)):
            reads.append(rng.choice([f"n = cmd[{k + 1}];", f"c = cmd[{k + 1}] + 1;", "n = *cmd;", "n = *cmd + c;", f"n = cmd[{k}];", "n = cmd->x;",
                                     "n = cmd[i];", "foo(&cmd);", "n = *cmd++;", "n = cmd;"]))
        amount = rng.choice(["6", "6", "4", "0x10", "8U", "0", "010"] if rng.random() < .2 else ["6", "4", "0x10", "2"])
        step = rng.choice([f"cmd += {amount};", f"cmd = cmd + {amount};", f"cmd += {amount};"])
        extra = rng.choice(["", "break;", "continue;", "return;"])
        label = rng.choice(["", "case 1:", "L1:", "default:"])
        arms.append((label, reads, step, extra))
    body = []
    for label, reads, step, extra in arms:
        if label:
            body.append(f"{ind}{label}")
        body += [f"{ind}{r}" for r in reads] + [f"{ind}{step}"] + ([f"{ind}{extra}"] if extra else [])
    text = "\n".join(body)
    if rng.random() < .5:
        text = f"{ind}switch (op) {{\n" + text + f"\n{ind}}}"
    if rng.random() < .5:
        text = f"{ind}while (1) {{\n" + text + f"\n{ind}}}"
    param = rng.choice(["u8 *cmd", "u8 *cmd", "int cmd", "s16 *cmd"])
    src = f"void func_80001({param}, int op) {{\n{ind}s32 n;\n{ind}s32 c;\n" + text + "\n}\n"
    if rng.random() < .05:
        src = src.replace("n = ", "__asm__ n = ", 1)
    return [src, rng.choice(["func_80001"] * 9 + ["other"])]


FUNCTIONS = {"cursor_advance_first.variants": args}
