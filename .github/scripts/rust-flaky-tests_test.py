import importlib
import json
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

flaky_tests = importlib.import_module("rust-flaky-tests").flaky_tests


class FlakyTests(unittest.TestCase):
    def test_再試行_初回の失敗内容を記録する(self):
        # Given
        report = ET.fromstring("""<testsuite><testcase classname="server" name="a"><flakyFailure message="timeout"><system-err>last</system-err></flakyFailure></testcase><testcase name="b"><failure/></testcase></testsuite>""")
        # When
        tests = list(flaky_tests(report))
        # Then
        self.assertEqual(tests, [{"test": "server::a", "failure": "timeout\nlast"}])

    def test_CIの入口_レポートのパスを受け取りJSONを出力する(self):
        # Given
        script = Path(__file__).with_name("rust-flaky-tests.py")
        with tempfile.TemporaryDirectory() as directory:
            report = Path(directory) / "junit.xml"
            report.write_text('<testsuite><testcase classname="cli" name="b"><flakyError message="failed"/></testcase></testsuite>')
            for argument in (report, "-"):
                with self.subTest(argument=argument):
                    # When
                    output = subprocess.check_output(
                        [sys.executable, script, argument],
                        input=report.read_bytes() if argument == "-" else None,
                    )
                    # Then
                    self.assertEqual(json.loads(output), [{"test": "cli::b", "failure": "failed"}])


if __name__ == "__main__":
    unittest.main()
