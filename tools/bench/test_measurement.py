"""The machine's part of a reference key (core.machine_key) on fake /proc and /sys files: the test guards a machine key
that misses a part (tooling-guidelines.md)."""
import shutil, unittest

from test_wall_time import Work  # noqa: E402  (test_wall_time puts tools/bench on the path)
import core  # noqa: E402


def fake_machine(root, **override):
    files = {"proc/cpuinfo": "model name\t: Fake CPU 7\nmicrocode\t: 0xa70410a\n",
             "proc/sys/kernel/osrelease": "7.2.11-200.fc44.x86_64\n",
             "proc/cmdline": "BOOT_IMAGE=/vmlinuz root=UUID=1234 rw mitigations=auto\n",
             "sys/devices/system/cpu/amd_pstate/status": "active\n",
             "sys/devices/system/cpu/cpu14/cpufreq/energy_performance_preference": "balance_performance\n",
             "sys/devices/system/cpu/cpufreq/boost": "1\n", "sys/devices/system/cpu/smt/control": "on\n",
             "sys/firmware/acpi/platform_profile": "balanced\n",
             "sys/class/power_supply/ACAD/type": "Mains\n", "sys/class/power_supply/ACAD/online": "1\n", **override}
    shutil.rmtree(root, ignore_errors=True)
    for name, text in files.items():
        (root / name).parent.mkdir(parents=True, exist_ok=True)
        (root / name).write_text(text)
    return core.machine_key([14], root)


class MachineTest(Work):
    def test_each_machine_part_changes_the_key(self):
        """Guards: a reference used on a machine whose state differs in a part the key misses."""
        changes = {"proc/cpuinfo": "model name\t: Fake CPU 8\nmicrocode\t: 0xa70410b\n",
                   "proc/sys/kernel/osrelease": "7.2.12-200.fc44.x86_64\n",
                   "proc/cmdline": "BOOT_IMAGE=/vmlinuz root=UUID=1234 rw mitigations=off\n",
                   "sys/devices/system/cpu/amd_pstate/status": "passive\n",
                   "sys/devices/system/cpu/cpu14/cpufreq/energy_performance_preference": "performance\n",
                   "sys/devices/system/cpu/cpufreq/boost": "0\n", "sys/devices/system/cpu/smt/control": "off\n",
                   "sys/firmware/acpi/platform_profile": "performance\n", "sys/class/power_supply/ACAD/online": "0\n"}
        base = fake_machine(self.dir / "root")
        for name, text in changes.items():
            with self.subTest(name):
                self.assertNotEqual(fake_machine(self.dir / "root", **{name: text}), base)
        self.assertEqual(fake_machine(self.dir / "root", **{"proc/cmdline": "BOOT_IMAGE=/b root=UUID=9 rw "
                                                            "mitigations=auto\n"}), base)  # the disk isn't the machine


if __name__ == "__main__":
    unittest.main()
