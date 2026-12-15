# Each helper of the bench machine (router and per-route function): its pushes and stack reservations before its first
# call or tail jump that leaves it, everywhere, and its size; the routers' indirect jump.
/^[0-9a-f]+ <sim_engine::native::(read|write)(_at)?::<sim_isa_armv8m::Armv8m, sim_model_bench::machine::BenchMachine, [0-9]+.*>:$/ {
  name=$0; sub(/^[0-9a-f]+ <sim_engine::native::/, "", name); gsub(/sim_isa_armv8m::Armv8m, sim_model_bench::machine::BenchMachine, /, "", name); gsub(/sim_engine::native::/, "", name)
  n=0; all=0; lines=0; entry=""; next}
name && /^$/ {print name, "entry-push", entry, "pushes", all, "lines", lines; name=""; next}
name {lines++; if (entry=="") entry = ($0 ~ /push|sub +\$0x[0-9a-f]+,%rsp/) ? "yes" : "no"}
name && /push|sub +\$0x[0-9a-f]+,%rsp/ {all++}
