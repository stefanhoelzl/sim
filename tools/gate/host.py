"""The share of the machine the host keeps for the desktop, its cores and its RAM: of the env stage's polite containers
(tools/env/env.py), and of `./x mutants`, which runs with no cgroup cap and reuses the RAM share. Standard library
only."""


def host_cores(cores):
    """Cores the host keeps of `cores`: an eighth, at least 1."""
    return max(cores // 8, 1)


def host_memory(total):
    """RAM bytes the host keeps of `total`: a quarter, at least 2 GiB."""
    return max(total // 4, 2 << 30)
