import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts" / "profile_search.py"


class ProfileSearchScriptTests(unittest.TestCase):
    def test_profile_search_reports_matches_and_elapsed_time(self):
        with tempfile.TemporaryDirectory() as tmp_dir:
            tmp_path = Path(tmp_dir)
            (tmp_path / "report.txt").write_text("data", encoding="utf-8")
            (tmp_path / "image.png").write_text("data", encoding="utf-8")

            result = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "--root",
                    tmp_dir,
                    "--pattern",
                    "report",
                    "--search-type",
                    "files",
                ],
                cwd=ROOT,
                capture_output=True,
                text=True,
                check=False,
            )

            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("Matches: 1", result.stdout)
            self.assertIn("Elapsed Seconds:", result.stdout)

    def test_profile_search_rejects_inverted_size_range(self):
        with tempfile.TemporaryDirectory() as tmp_dir:
            result = subprocess.run(
                [
                    sys.executable,
                    str(SCRIPT),
                    "--root",
                    tmp_dir,
                    "--pattern",
                    "report",
                    "--min-file-size",
                    "20",
                    "--max-file-size",
                    "10",
                ],
                cwd=ROOT,
                capture_output=True,
                text=True,
                check=False,
            )

            self.assertNotEqual(result.returncode, 0)
            self.assertIn("--min-file-size cannot be greater than --max-file-size", result.stderr)
