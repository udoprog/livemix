"""Exercise the runner with a fake Cargo, without compiling the workspace."""

import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = Path(__file__).with_name("repeat-livemix-lib.sh").resolve()


class RepeatLibTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.calls = self.root / "calls.jsonl"
        cargo = self.root / "cargo"
        cargo.write_text("""#!/usr/bin/env python3
import json, os, pathlib, sys
calls = pathlib.Path(os.environ['CALLS'])
run = len(calls.read_text().splitlines()) + 1 if calls.exists() else 1
with calls.open('a') as out:
    out.write(json.dumps([sys.argv[1:], os.getcwd(), os.environ['RUST_MIN_STACK']]) + '\\n')
print(f'output from run {run}', flush=True)
print(f'stderr from run {run}', file=sys.stderr, flush=True)
sys.exit(37 if run == int(os.environ.get('FAIL_RUN', '0')) else 0)
""")
        cargo.chmod(0o755)
        self.env = dict(os.environ, PATH=f"{self.root}:{os.environ['PATH']}",
                        TMPDIR=str(self.root), CALLS=str(self.calls))
        self.env.pop("RUST_MIN_STACK", None)

    def run_script(self, *args):
        return subprocess.run(["bash", str(SCRIPT), *args], cwd=self.root,
                              env=self.env, text=True, capture_output=True)

    def read_calls(self):
        return [json.loads(line) for line in self.calls.read_text().splitlines()]

    def test_default_runs_only_the_lib_suite_from_the_repository(self):
        result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.read_calls()
        self.assertEqual(len(calls), 10)
        for args, cwd, stack in calls:
            self.assertEqual(args, ["test", "-p", "livemix", "--lib", "--"])
            self.assertEqual(cwd, str(SCRIPT.parent.parent))
            self.assertEqual(stack, "536870912")
        self.assertIn("Passed all 10", result.stdout)

    def test_first_failure_stops_and_retains_both_output_streams(self):
        self.env["FAIL_RUN"] = "2"
        result = self.run_script("5")
        self.assertEqual(result.returncode, 37)
        self.assertEqual(len(self.read_calls()), 2)
        self.assertIn("Failed run 2/5", result.stderr)
        self.assertIn("output from run 2", result.stdout)
        self.assertIn("stderr from run 2", result.stdout)
        logs = list(self.root.glob("livemix-lib-repeat.*/run-*.log"))
        self.assertEqual(len(logs), 2)

    def test_harness_arguments_and_stack_override_are_preserved(self):
        self.env["RUST_MIN_STACK"] = "123456"
        result = self.run_script("2", "--", "history log", "--nocapture")
        self.assertEqual(result.returncode, 0, result.stderr)
        for args, _, stack in self.read_calls():
            self.assertEqual(args[-3:], ["--", "history log", "--nocapture"])
            self.assertEqual(stack, "123456")

    def test_invalid_counts_and_cargo_options_do_not_run_cargo(self):
        for args in [("0",), ("-1",), ("1001",), ("99999999999999999999",),
                     ("1.5",), ("oops",), ("2", "--workspace")]:
            with self.subTest(args=args):
                self.assertEqual(self.run_script(*args).returncode, 2)
                self.assertFalse(self.calls.exists())

    def test_help_does_not_run_cargo(self):
        result = self.run_script("--help")
        self.assertEqual(result.returncode, 0)
        self.assertIn("Usage:", result.stdout)
        self.assertFalse(self.calls.exists())


if __name__ == "__main__":
    unittest.main()
