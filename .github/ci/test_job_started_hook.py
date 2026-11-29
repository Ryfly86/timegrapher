"""Offline tests of the workstation runners' job-started hook (agents#48):
only this repository's push to main, runs started by hand and pull requests
from its own branches get past it. No network."""

import json
import os
import pathlib
import shutil
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
HOOK = ROOT / ".github/self-hosted/job-started.sh"
INSTALL = (ROOT / ".github/self-hosted/otg-runner.sh").read_text(encoding="utf-8")
REPO = "peterhudson/timegrapher"

# The hook runs on Linux only (the workstation); /usr/bin/python3 and bash.
NEEDS_BASH = unittest.skipIf(os.name == "nt" or not shutil.which("bash"), "needs bash")


def pr(head_repo):
    return {"pull_request": {"head": {"repo": head_repo and {"full_name": head_repo}}}}


class Hook(unittest.TestCase):
    def run_hook(self, event_name, event, repo=REPO, ref="refs/heads/main", event_file=True,
                 **extra_env):
        with tempfile.TemporaryDirectory() as tmp:
            path = pathlib.Path(tmp) / "event.json"
            if event_file:
                path.write_text(event if isinstance(event, str) else json.dumps(event))
            env = {"PATH": os.environ["PATH"], "GITHUB_REPOSITORY": repo,
                   "GITHUB_EVENT_NAME": event_name, "GITHUB_REF": ref,
                   "GITHUB_EVENT_PATH": str(path), **extra_env}
            return subprocess.run(["bash", str(HOOK)], env=env, capture_output=True).returncode

    @NEEDS_BASH
    def test_our_own_code_gets_through(self):
        self.assertEqual(self.run_hook("push", {}), 0)
        self.assertEqual(self.run_hook("workflow_dispatch", {}, ref="refs/heads/some-branch"), 0)
        self.assertEqual(self.run_hook("pull_request", pr(REPO), ref="refs/pull/1/merge"), 0)

    @NEEDS_BASH
    def test_everything_else_fails_the_job(self):
        cases = {
            "a fork's pull request": ("pull_request", pr("someone/timegrapher"), {}),
            "a deleted fork's pull request": ("pull_request", pr(None), {}),
            "a pull request event with no pull request": ("pull_request", {}, {}),
            "Dependabot's pull request": ("pull_request", {"pull_request": {
                "head": {"repo": {"full_name": REPO}}, "user": {"login": "dependabot[bot]"}}}, {}),
            "an unreadable event file": ("pull_request", "not json {", {}),
            "pull_request_target": ("pull_request_target", pr(REPO), {}),
            "a push to another branch": ("push", {}, {"ref": "refs/heads/other"}),
            "another repository": ("push", {}, {"repo": "someone/else"}),
            "no event file": ("push", {}, {"event_file": False}),
        }
        for what, (name, event, extra) in cases.items():
            with self.subTest(what):
                self.assertNotEqual(self.run_hook(name, event, **extra), 0)

    @NEEDS_BASH
    def test_the_repository_setting_is_read_under_its_otg_name_then_its_tg_name(self):
        other = "someone/else"
        self.assertEqual(self.run_hook("push", {}, repo=other, OTG_RUNNER_REPO=other,
                                       TG_RUNNER_REPO=REPO), 0)
        self.assertNotEqual(self.run_hook("push", {}, OTG_RUNNER_REPO=other,
                                          TG_RUNNER_REPO=REPO), 0)
        self.assertEqual(self.run_hook("push", {}, repo=other, TG_RUNNER_REPO=other), 0)

    def test_install_sets_the_hook_where_the_runner_account_cannot_change_it(self):
        self.assertIn("install -o root -g root -m 755", INSTALL)
        self.assertIn("\nHOOK=/usr/local/lib/$CMD/job-started.sh\n", INSTALL)
        # In the root-owned service drop-in, not the runner's own .env.
        self.assertIn("\nEnvironment=ACTIONS_RUNNER_HOOK_JOB_STARTED=$HOOK\n", INSTALL)
        self.assertNotIn(">> \"$dir/.env\"", INSTALL)

    def test_a_runner_survives_a_test_that_runs_out_of_memory(self):
        for line in ("MemoryMax=${mem}G", "CPUQuota=${threads}00%", "OOMPolicy=continue",
                     "Restart=on-failure"):
            self.assertIn(f"\n{line}\n", INSTALL)

    def test_the_runners_together_leave_a_quarter_of_the_memory_for_peter(self):
        self.assertIn("* 3 / 4 / n / 1048576 ))", INSTALL)
        self.assertIn('[ "$mem" -le 24 ] || mem=24', INSTALL)

    def test_uninstall_keeps_a_runner_home_that_is_its_own_disk(self):
        body = INSTALL.split("cmd_uninstall() {", 1)[1].split("\n}\n", 1)[0]
        keep, wipe = body.split('if mountpoint -q "$HOME_DIR"; then', 1)[1].split("else", 1)
        self.assertIn('userdel "$USER_NAME"', keep)
        self.assertNotIn("-r", keep)
        self.assertIn('userdel -r "$USER_NAME"', wipe)
        self.assertEqual(body.count("userdel -r"), 1)
        self.assertIn('rm -f "$HOME_DIR"/runner-*/.credentials* "$HOME_DIR"/runner-*/.runner', keep)

    def test_install_needs_a_token_only_for_a_runner_not_yet_registered(self):
        body = INSTALL.split("cmd_install() {", 1)[1].split("\n}\n", 1)[0]
        self.assertIn('if [ -z "$token" ] || [ "$token" = - ]; then', body)
        self.assertIn('[ -f "$HOME_DIR/runner-$i/.runner" ] || die "give the registration token', body)
        # A re-run without COUNT keeps the saved count, not 4.
        self.assertIn('n="${2:-$(count)}"', body)

    def test_each_runner_has_its_own_rust_toolchains(self):
        # Three runners sharing ~/.rustup raced on a new stable release.
        self.assertIn("\nEnvironment=RUSTUP_HOME=$HOME_DIR/cache/$i/rustup\n", INSTALL)
        self.assertIn("\nEnvironment=CARGO_HOME=$HOME_DIR/cache/$i/cargo\n", INSTALL)

    def test_re_running_install_rewrites_a_registered_runners_service_settings(self):
        # The live runners got per-runner toolchains by hand; a re-run of
        # install must write the drop-in for them too, not skip them.
        loop = INSTALL.split('for i in $(seq 1 "$n"); do\n    dir="$HOME_DIR/runner-$i"', 1)[1].split("\n  done\n", 1)[0]
        registered, rest = loop.split('if [ -f "$dir/.runner" ]; then', 1)
        branch, after = rest.split("\n    fi\n", 1)
        self.assertNotIn("continue", branch)
        self.assertIn('cat > "/etc/systemd/system/$(unit "$i").d/$CMD.conf"', after)
        self.assertIn("`otg-runner pause`, then `sudo bash otg-runner.sh install - COUNT`", INSTALL)

    def test_install_leaves_disk_for_every_runner_building_at_once(self):
        self.assertIn("local floor=$(( base + 40 * n ))", INSTALL)
        # 100 GB for Peter's takes unless the runners' home is shown to be
        # on another disk; a home not made yet keeps 100 (Vernon 112).
        self.assertIn('if [ -n "$own" ] && [ -n "$home" ] && [ "$own" != "$home" ]; then base=20; fi', INSTALL)

    def test_the_disk_floor_is_decided_after_the_runner_home_exists(self):
        body = INSTALL.split("cmd_install() {", 1)[1].split("\n}\n", 1)[0]
        self.assertLess(body.index('  mkdir -p "$HOME_DIR"\n'), body.index("  local base=100 own home\n"))
        self.assertLess(body.index("  local floor=$(( base + 40 * n ))\n"),
                        body.index("\nEnvironment=OTG_MIN_FREE_GB=$floor\n"))

    @NEEDS_BASH
    def test_a_floor_base_df_cannot_name_keeps_100_gb(self):
        body = INSTALL.split("cmd_install() {", 1)[1]
        start = body.index("  local base=100 own home\n")
        snippet = body[start:body.index("  local floor=", start)]
        script = f'f() {{\nHOME_DIR=/no/such/runner-home\n{snippet}echo "$base"\n}}\nf\n'
        got = subprocess.run(["bash", "-c", script], capture_output=True, text=True,
                             check=True).stdout.strip()
        self.assertEqual(got, "100")
        self.assertIn("\nEnvironment=OTG_MIN_FREE_GB=$floor\n", INSTALL)

    @NEEDS_BASH
    def test_a_machine_installed_before_the_move_keeps_its_tg_names(self):
        # #2606: new installs use otg names; the live tg runners must keep
        # working (pause, resume, re-install) until they are moved.
        start = INSTALL.index("\nif [ ! -e /etc/otg-runner.conf ]")
        names = INSTALL[start:INSTALL.index("\n# Packages", start)]
        show = 'echo "$CMD $USER_NAME $HOME_DIR $CONF $HOOK $LABEL"'
        want = {
            (): "otg-runner otgrunner /home/otgrunner /etc/otg-runner.conf "
                "/usr/local/lib/otg-runner/job-started.sh otg-linux",
            ("tg",): "tg-runner tgrunner /home/tgrunner /etc/tg-runner.conf "
                     "/usr/local/lib/tg-runner/job-started.sh tg-linux",
            ("tg", "otg"): "otg-runner otgrunner /home/otgrunner /etc/otg-runner.conf "
                           "/usr/local/lib/otg-runner/job-started.sh otg-linux",
            ("otg",): "otg-runner otgrunner /home/otgrunner /etc/otg-runner.conf "
                      "/usr/local/lib/otg-runner/job-started.sh otg-linux",
        }
        for confs, expected in want.items():
            with self.subTest(confs=confs), tempfile.TemporaryDirectory() as tmp:
                for p in confs:
                    (pathlib.Path(tmp) / f"{p}-runner.conf").write_text("COUNT=5\n")
                script = names.replace("/etc/otg-runner.conf ]", f"{tmp}/otg-runner.conf ]")
                script = script.replace("/etc/tg-runner.conf ]", f"{tmp}/tg-runner.conf ]")
                got = subprocess.run(["bash", "-c", script + "\n" + show], capture_output=True,
                                     text=True, check=True).stdout.strip()
                self.assertEqual(got, expected)

    def test_the_service_sets_each_setting_under_both_names(self):
        # Copies of .github/ci from before #2606 read only the TG_ names.
        for name, value in (("RUNNER_REPO", "$REPO"), ("CACHE", "$HOME_DIR/cache/$i"),
                            ("MIN_FREE_GB", "$floor")):
            for prefix in ("OTG_", "TG_"):
                self.assertIn(f"\nEnvironment={prefix}{name}={value}\n", INSTALL)
        self.assertIn('install -m 755 "$0" "/usr/local/bin/$CMD"', INSTALL)


if __name__ == "__main__":
    unittest.main()
