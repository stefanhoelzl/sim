"""The comparisons of `hw.py test` that would pass a wrong module silently: the descriptors against fw-core's identity,
and the session line against the tree's build ID and the identity's protocol version."""
import pathlib, sys, types, unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools/hw"))
for name in ("usb", "usb.core", "usb.util"):  # pyusb: only the USB seam needs it, which these tests don't reach
    sys.modules.setdefault(name, types.ModuleType(name))
import hw  # noqa: E402

SERIAL = "0123456789ABCDEF"
CLI_OUTPUT = (ROOT / "tools/hw/testdata/fw-host-cli-test.txt").read_text()  # a real run's output
BUILD_ID = "a1800b0380548251745dabe6019b74cf6913ce17"  # the build ID of that run
IDENTITY = {
    "vid": 4617, "pid": 1, "manufacturer": "sim", "product": "fw bridge", "serial_number_digits": 16,
    "max_power_ma": 500, "protocol": 1, "build_id": BUILD_ID,
    "interfaces": [{"number": 0, "class": 255, "subclass": 0, "protocol": 1, "string": "Reset", "endpoints": []},
                   {"number": 1, "class": 255, "subclass": 0, "protocol": 0, "string": "fw bridge",
                    "endpoints": [{"transfer": "bulk", "direction": "out", "max_packet_size": 64},
                                  {"transfer": "bulk", "direction": "in", "max_packet_size": 64}]}],
}


def module(**changes):
    """The descriptors of a module that matches IDENTITY, with `changes`."""
    found = {key: value for key, value in IDENTITY.items() if key not in hw.NOT_DESCRIPTORS}
    return {**found, "serial_number": SERIAL, **changes}


class CheckIdentityTest(unittest.TestCase):
    def test_a_matching_module_passes(self):
        hw.check_identity(IDENTITY, module())

    def test_a_wrong_value_fails(self):
        interfaces = [dict(IDENTITY["interfaces"][0], string="Other"), IDENTITY["interfaces"][1]]
        for changes in ({"product": "other"}, {"interfaces": interfaces}, {"interfaces": []}, {"extra": 1},
                        {"serial_number": "0123456789abcdef"}, {"serial_number": None}):
            with self.subTest(changes=changes), self.assertRaises(hw.Failure):
                hw.check_identity(IDENTITY, module(**changes))


class CheckSessionTest(unittest.TestCase):
    def test_the_recorded_run_passes(self):
        hw.check_session(IDENTITY, BUILD_ID, CLI_OUTPUT, "log")

    def test_another_build_id_or_protocol_or_no_session_line_fails(self):
        for ident, output in (("other", CLI_OUTPUT), (BUILD_ID, CLI_OUTPUT.replace("protocol 1", "protocol 2")),
                              (BUILD_ID, CLI_OUTPUT.split("\n", 1)[1])):
            with self.subTest(ident=ident, output=output[:40]), self.assertRaises(hw.Failure):
                hw.check_session(IDENTITY, ident, output, "log")


if __name__ == "__main__":
    unittest.main()
