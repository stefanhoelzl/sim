# The route maps' rule (route-maps.md, "The rule"): per map, a scheme's regret is the mean over the benchmarks of
# window / the better scheme's window - 1. Input: maps.sh's windows.txt, "map kind benchmark status window".
$4 == 0 && NF == 5 { w[$1, $2, $3] = $5; maps[$1]; benches[$3]; kinds[$2] }
END {
  printf "%-4s %10s %10s   %s\n", "map", "tree", "table", "per benchmark: table / tree - 1"
  for (m in maps) {
    n = 0; delete r
    line = ""
    for (b in benches) {
      t = w[m, "tree", b]; f = w[m, "table", b]
      if (t == "" || f == "") continue
      best = (t < f) ? t : f
      r["tree"] += t / best - 1; r["table"] += f / best - 1; n++
      line = line sprintf(" %s %+.2f%%", b, 100 * (f / t - 1))
    }
    printf "%-4s %9.2f%% %9.2f%%  n=%d %s\n", m, 100 * r["tree"] / n, 100 * r["table"] / n, n, line
  }
}
