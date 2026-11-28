#!/usr/bin/env bash
# Which runner the heavy Linux jobs of ci.yml use (agents#48): the
# self-hosted runners labelled tg-linux on Peter's workstation, or GitHub's
# ubuntu-24.04. Writes test=, regress= and quick= to $GITHUB_OUTPUT, each
# JSON for runs-on: test for the two Linux test halves, regress for the
# three regress checks, quick for a draft's quick job.
#
# The workstation is used only when all of these hold:
#   - the code is ours: a push to main, a run started by hand, or a pull
#     request from a branch of this repository (never a fork's, never
#     Dependabot's). TRUSTED is worked out in ci.yml from the event.
#   - the switch is not off: repository variable SELF_HOSTED_LINUX
#     ("off" sends every run to GitHub; `tg-runner pause` sets it).
#   - enough tg-linux runners are online and idle, read live from the
#     runners API with RUNNER_STATUS_TOKEN (a read-only token; GitHub's own
#     token cannot list runners). No token or an API error means GitHub's
#     runners, so nothing waits on a sleeping machine.
# Idle, not just online (agents#47): a few runners would otherwise queue
# every run's Linux jobs behind each other while GitHub's sat free. So each
# group goes to the workstation only if it fits there now, the three
# regress checks first (their corpus audio is kept on the machine; on
# GitHub each job restores 7 GB), then the two test halves:
#   idle >= 5: both groups; >= 3: regress; >= 2: the test halves;
#   quick (a draft's only job) needs 1.
# Two runs deciding at once can both count the same idle runners; one then
# waits a job's length, as it would for a busy hosted runner.
# Inputs: TRUSTED, SWITCH, REPO, GH_TOKEN. Offline tests: test_linux_runner.py.
set -u
hosted='"ubuntu-24.04"'
self='["self-hosted","tg-linux"]'
idle=0
if [ "${TRUSTED:-}" != true ]; then
  echo "Not our own branch: GitHub's runners."
elif [ "${SWITCH:-}" = off ]; then
  echo "SELF_HOSTED_LINUX is off: GitHub's runners."
elif [ -z "${GH_TOKEN:-}" ]; then
  echo "No RUNNER_STATUS_TOKEN: GitHub's runners."
elif ! idle="$(gh api "repos/$REPO/actions/runners?per_page=100" \
    --jq '[.runners[] | select(.status == "online" and .busy == false) | select(any(.labels[]; .name == "tg-linux"))] | length')"; then
  echo "Could not read the runners: GitHub's runners."
  idle=0
fi
case "$idle" in ''|*[!0-9]*) echo "Unreadable runner count: GitHub's runners."; idle=0 ;; esac
echo "idle tg-linux runners: $idle"
regress="$hosted" test="$hosted" quick="$hosted"
if [ "$idle" -ge 5 ]; then
  regress="$self" test="$self"
elif [ "$idle" -ge 3 ]; then
  regress="$self"
elif [ "$idle" -ge 2 ]; then
  test="$self"
fi
if [ "$idle" -ge 1 ]; then quick="$self"; fi
for pair in "test=$test" "regress=$regress" "quick=$quick"; do
  echo "$pair"
  echo "$pair" >> "$GITHUB_OUTPUT"
done
