"""The image's pins (env.py, image_pins). Guards: a pin the image uses that its tag misses, so that a bump silently runs
the old image; and a native tool's pin in the tag, so that its bump rebuilds the image and the firmware corpus."""
import copy, pathlib, sys, unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import env  # noqa: E402

VERSIONS = {"base": {"image": "debian"}, "download": [{"name": "native", "version": "1", "sha256": "a"}, {"name": "used", "version": "2", "sha256": "b"},
                         {"name": "used-too", "version": "2", "sha256": "c"}]}
CONTAINERFILE = "RUN tar -xzf /dl/used-2/used.tar.gz -C /opt \\\n    && install /dl/used-too-2/x /dl/used-2/y /opt\n"


class ImagePinsTest(unittest.TestCase):
    def pins(self, change=lambda v: None):
        versions = copy.deepcopy(VERSIONS)
        change(versions)
        return env.image_pins(versions, CONTAINERFILE)

    def test_the_pins_are_the_named_downloads(self):
        self.assertEqual([d["name"] for d in self.pins()["download"]], ["used", "used-too"])

    def test_a_native_tools_bump_changes_nothing(self):
        self.assertEqual(self.pins(lambda v: v["download"][0].update(version="9")), self.pins())

    def test_each_pin_of_the_image_counts(self):
        for change in (lambda v: v["base"].update(image="other"),
                       lambda v: v["download"][1].update(sha256="9")):
            self.assertNotEqual(self.pins(change), self.pins())

    def test_a_named_download_without_a_pin_fails(self):
        with self.assertRaisesRegex(SystemExit, "names /dl/used-2, which"):
            self.pins(lambda v: v["download"][1].update(version="9"))


if __name__ == "__main__":
    unittest.main()
