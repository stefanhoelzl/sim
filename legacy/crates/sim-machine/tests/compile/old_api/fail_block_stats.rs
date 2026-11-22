// Exact block counts come with a counting or a full recorder: no block-statistics option.
use sim_machine::BlockStats;

fn main() {
    let _ = sim_machine::EngineConfig::production().with_block_stats(BlockStats::Exact);
}
