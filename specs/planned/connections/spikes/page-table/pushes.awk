/^[0-9a-f]+ <sim_engine::native::(read|write)::<.*BenchMachine, [0-9]>>:/ {name=$0; sub(/^[0-9a-f]+ <sim_engine::native::/, "", name); sub(/sim_isa_armv8m::Armv8m, sim_model_bench::machine::/, "", name); n=0; lines=0; tables=0; calls=0; next}
name && /^$/ {print name, "pushes", n, "lines", lines, "indirect-jumps", tables, "calls", calls; name=""; next}
name {lines++}
name && /push|sub +\$0x[0-9a-f]+,%rsp/ {n++}
name && /jmp +\*%/ {tables++}
name && /call / {calls++}
