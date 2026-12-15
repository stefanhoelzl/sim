/^[0-9a-f]+ <sim_engine::native::(read|write)::/ {name = $0; sub(/^[0-9a-f]+ <sim_engine::native::/, "", name); sub(/sim_isa_armv8m::Armv8m, sim_model_bench::machine::/, "", name); route = 0; n = 0; rows = "-"; next}
name && /^$/ {print name, n, rows; name = ""; next}
name && /shr +\$0xa,/ {route = 1}
name && !route && /push|sub +\$0x[0-9a-f]+,%rsp/ {n++}
name && route && match($0, /cmp +\$0x[0-9a-f]+,/) {bound = substr($0, RSTART, RLENGTH)}
name && route && rows == "-" && /jmp +\*%/ {rows = bound}
