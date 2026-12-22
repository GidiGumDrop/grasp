"""Verify the rule snippets people copy. Never execute Markdown as shell commands."""

from pathlib import Path
import re
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]
BINARY = ROOT / "target/release/grasp"


def rules(page):
    return re.findall(r"^```prolog\n((?:rule|external)\(.*?\n)^```$", page, re.M | re.S)


class Documentation(unittest.TestCase):
    def setUp(self):
        workspace = tempfile.TemporaryDirectory()
        self.addCleanup(workspace.cleanup)
        self.root = Path(workspace.name)
        self.rules = self.root / ".grasp"
        self.rules.mkdir()

    def grasp(self, *args):
        result = subprocess.run(
            [BINARY, *args], cwd=self.root, capture_output=True, text=True, timeout=30,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        return result.stdout

    def test_every_recipe_lints_in_isolation(self):
        page = (ROOT / "docs/cookbook.md").read_text()
        recipes = rules(page)
        self.assertEqual(len(recipes), 20)
        for index, source in enumerate(recipes, 1):
            with self.subTest(recipe=index):
                (self.rules / "recipe.lp").write_text(source)
                self.grasp("lint")

    def test_first_contribution(self):
        page = (ROOT / "docs/first-contribution.md").read_text()
        rule, = rules(page)
        (self.rules / "no_print.lp").write_text(rule)
        snippets = re.findall(
            r'''^cat <<'EOF' > "\$demo"/([\w./-]+)\n(.*?)^EOF$''', page, re.S | re.M,
        )
        self.assertEqual(len(snippets), 3)
        for name, source in snippets:
            path = (self.root / name).resolve()
            self.assertTrue(path.is_relative_to(self.root))
            path.parent.mkdir(exist_ok=True, parents=True)
            path.write_text(source)
        self.grasp("lint")
        self.assertIn("builtins.print", self.grasp("facts", "--path", "app.py"))
        self.assertIn("2 examples for 1 rule", self.grasp("test", "--rule", "no-print", "-v"))
        self.assertIn("warning[no-print]", self.grasp("check", "--no-server", "--no-cache"))
        self.assertIn("app.py:2", self.grasp("explain", "--no-server", "no-print"))
