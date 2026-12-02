"""share.py COUNT_JSON: the executed redundant bytes of the sites the feature takes onto the encoder (the lines of
d1a4d0061), per site group, and their share of all."""
import collections, json, sys

SITES = {
    "Emitter::lea, lea r32, [base + disp]": ["translate/emitter.rs:408", "translate/emitter.rs:410"],
    "Emitter::write, mov r32, r32": ["translate/emitter.rs:453", "translate/emitter.rs:458"],
    "Emitter::address, mov r32, r32 and lea r32, [base + index * scale]": [
        "translate/emitter.rs:384", "translate/emitter.rs:391", "translate/emitter.rs:392",
        "translate/emitter.rs:393", "translate/emitter.rs:394"],
    "Emitter::read_into, mov r32, r32 and mov r32, imm": ["translate/emitter.rs:427", "translate/emitter.rs:430"],
    "Emitter::owned, mov r32, r32": ["translate/emitter.rs:360"],
    "Emitter::branch_indirect, mov r32, r32": ["translate/emitter.rs:542"],
    "memory.rs store, mov r32, r32": ["translate/memory.rs:177", "translate/memory.rs:180", "translate/memory.rs:182"],
    "memory.rs staged, mov r32, [rsp + disp]": ["translate/memory.rs:237"],
    "BlockOut::load_region, mov r64, [rsp + disp]": ["exec/block.rs:651", "exec/block.rs:652"],
    "BlockOut::move_to_eax, mov r32, r32": ["exec/block.rs:843"],
    "emit.rs shift_by, shl/shr/sar r32, imm8": ["descriptions/emit.rs:147", "descriptions/emit.rs:148",
                                                "descriptions/emit.rs:149"],
    "alu.rs copy, mov r32, r32 and mov r32, imm": ["descriptions/alu.rs:215", "descriptions/alu.rs:217"],
    "emit.rs add, lea r32, [base + index] and mov r32, r32": ["descriptions/emit.rs:80", "descriptions/emit.rs:90"],
    "emit.rs shifted, mov r32, r32 and mov r32, imm": ["descriptions/emit.rs:122", "descriptions/emit.rs:125",
                                                        "descriptions/emit.rs:130"],
    "emit.rs product, mov r32, r32": ["descriptions/emit.rs:168"],
    "emit.rs rrx, mov r32, imm and lea r32, [base + index]": ["descriptions/emit.rs:180"],
    "multiply.rs Mla, lea r32, [base + index]": ["descriptions/multiply.rs:46"],
    "the hand encoders: with_imm! (alu.rs, emit.rs), FlagScope::cmp, the budget: op r32/r64, imm": [
        "descriptions/alu.rs:202", "descriptions/alu.rs:204", "descriptions/alu.rs:206", "descriptions/alu.rs:340",
        "descriptions/emit.rs:94", "translate/emitter.rs:704", "translate/emitter.rs:709", "translate/emitter.rs:711",
        "exec/block.rs:754", "exec/block.rs:756"],
}

data = json.load(open(sys.argv[1]))["marked"]
by_site = collections.Counter()
total = 0
for stem, d in data.items():
    total += d["totals"]["red_bytes"]
    for site, f, kind, what, v in d["rows"]:
        if what == "bytes":
            by_site[site] += v
acc = 0
for name, sites in SITES.items():
    b = sum(v for s, v in by_site.items() if any(s.endswith(x) for x in sites))
    acc += b
    print(f"{name:96} {b:>12,} {100 * b / total:6.2f} % {100 * acc / total:6.2f} %")
print(f"{'all of them':96} {acc:>12,} {100 * acc / total:6.2f} %  of {total:,}")
