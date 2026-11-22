//! The cycle search of the build's derivation check ([`crate::BuildError::DerivationCycle`]): a depth-first search
//! over the slots, with an edge for every clock net.

/// How far the search has come with a node.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    Not,
    /// On the current path, at this depth.
    OnPath(usize),
    /// Every node it reaches is searched, and none closes a cycle.
    Done,
}

/// A cycle of the directed graph whose edges go from node `n` to every node of `next[n]` (a node with an edge to
/// itself is one): its nodes in edge order, from the first node of the current path that an edge reaches again;
/// `None` if the graph has none.
pub(crate) fn cycle(next: &[Vec<usize>]) -> Option<Vec<usize>> {
    let mut seen = vec![Seen::Not; next.len()];
    (0..next.len()).find_map(|start| search(next, &mut seen, start))
}

/// The search from `start` (nothing, if an earlier one reached it): the first cycle it closes.
fn search(next: &[Vec<usize>], seen: &mut [Seen], start: usize) -> Option<Vec<usize>> {
    if seen[start] != Seen::Not {
        return None;
    }
    seen[start] = Seen::OnPath(0);
    // The path, each node with the number of its edges taken.
    let mut path = vec![(start, 0)];
    while let Some(&mut (n, ref mut taken)) = path.last_mut() {
        let Some(&to) = next[n].get(*taken) else {
            seen[n] = Seen::Done;
            path.pop();
            continue;
        };
        *taken += 1;
        match seen[to] {
            Seen::Not => {
                seen[to] = Seen::OnPath(path.len());
                path.push((to, 0));
            }
            Seen::OnPath(from) => {
                return Some(path[from..].iter().map(|&(p, _)| p).collect());
            }
            Seen::Done => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::cycle;

    #[test]
    fn a_graph_without_a_cycle_has_none_even_where_two_paths_meet() {
        // 0 -> 1 -> 3, 0 -> 2 -> 3: node 3 is searched once, and the second path meets it done.
        assert_eq!(cycle(&[vec![1, 2], vec![3], vec![3], vec![]]), None);
    }

    #[test]
    fn a_cycle_is_given_in_edge_order_from_the_node_it_closes_at() {
        // 0 -> 1 -> 2 -> 1: the cycle is 1, 2; node 0 leads to it but is not on it.
        assert_eq!(cycle(&[vec![1], vec![2], vec![1]]), Some(vec![1, 2]));
    }

    #[test]
    fn a_cycle_starts_at_the_depth_of_the_node_it_closes_at_after_a_branch_was_left() {
        // 0 -> 1 -> 4 (done), then 1 -> 2 -> 3 -> 2: the path is 0, 1, 2, 3 and the cycle 2, 3, from depth 2.
        let next = [vec![1], vec![4, 2], vec![3], vec![2], vec![]];
        assert_eq!(cycle(&next), Some(vec![2, 3]));
    }

    #[test]
    fn a_node_wired_to_itself_is_a_cycle_and_a_later_start_finds_it() {
        // Node 0 reaches nothing; the search from node 1 finds its own edge.
        assert_eq!(cycle(&[vec![], vec![1]]), Some(vec![1]));
    }
}
