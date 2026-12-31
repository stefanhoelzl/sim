#!/usr/bin/env bash
# The host instructions of one case of the toys by the function they run in, per operation: "CASE WAY K" as pads-toys.sh.
n=1000; bin=target/native/release/examples/pads; out=$(mktemp -p target)
for case in "$@"; do
  valgrind -q --tool=callgrind --toggle-collect='pads::window*' --callgrind-out-file="$out" $bin $case $n > /dev/null 2>&1
  echo "== $case"
  callgrind_annotate --threshold=100 --auto=no --show-percs=no "$out" 2>/dev/null | grep -E '^ *[0-9,]+ +[^ ]+:' | awk -v n=$n '{
    v=$1; gsub(",","",v); k="other: " substr($0,1,150);
    if (/memory::waves/) k="waves: the loops, the views, the marks to the next wave"; else if (/deliver_marked/) k="deliver_marked: the first wave";
    else if (/memory::commit::.*(PadOf|LineOf)/) k=(/LineOf/ ? "commit into a pad" : "commit into a net"); else if (/memory::commit::/) k="commit, other";
    else if (/memory::react::.*PadOf/) k="react: the net"; else if (/memory::react::.*Hears/) k="react: the external pad"; else if (/memory::react::/) k="react: the pin s own pad";
    else if (/memory::marks::/) k="marks: a call per word of marks"; else if (/pads::port<|Port<|Gpio/) k="the GPIO model s write";
    else if (/write_general|write_wired|watched_general|::write::|write_watched/) k="the bus s route and access"; else if (/window|Bus.*wake|wake_through|head|end_run/) k="the toy s loop and Bus::wake";
    t[k]+=v} END{for(k in t) printf "%9.1f  %s\n", t[k]/n, k}' | sort -rn
done
rm "$out"
