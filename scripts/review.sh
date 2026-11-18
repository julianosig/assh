#!/bin/sh
# Second-opinion review by the Codex CLI. The reviewer runs read-only.
#
#   scripts/review.sh plan  < plan.md            review a plan before coding
#   scripts/review.sh diff [<base>] < intent.md  review the change afterwards
#
# `diff` reviews the commits in <base>..HEAD plus uncommitted work; without
# <base> it reviews uncommitted work only. The text on stdin says what the
# change is meant to do; it is required for `plan` and optional for `diff`.
#
# Prints the review and exits 0. Exits 1 when no review was produced: treat
# that as "not reviewed", never as approval.
#
# Environment: ASSH_REVIEW_MODEL (default gpt-6.2-sol),
#              ASSH_REVIEW_EFFORT (default high).
set -eu

usage() {
    sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//' >&2
    exit 2
}

[ $# -ge 1 ] || usage
mode=$1
shift

if [ -n "${ASSH_REVIEW:-}" ]; then
    echo "review.sh: already inside a review; the reviewer must not start another" >&2
    exit 1
fi
command -v codex >/dev/null 2>&1 || {
    echo "review.sh: codex CLI not found; no review was produced" >&2
    exit 1
}
cd "$(git rev-parse --show-toplevel)"

input=
if [ ! -t 0 ]; then
    input=$(cat)
fi

rules='You are the reviewer for the assh repository. AGENTS.md holds its conventions.
Do not modify any file and do not run scripts/review.sh: only review.

Report what matters: correctness, security (shell quoting of remote commands,
file permissions, anything derived from remote or user input), soundness of
unsafe code, blocking calls on the async runtime, missing or weak tests, and
violations of AGENTS.md. Skip anything rustfmt or Clippy already enforces.

Format: one finding per line, most severe first:
  [blocker|major|minor] path:line - the problem - the fix you suggest
Verify every finding against the code before reporting it. If there is
nothing to report, say so. Finish with exactly one line:
  VERDICT: approve
or
  VERDICT: changes-requested
Stay under 600 words.'

case $mode in
plan)
    [ -n "$input" ] || {
        echo "review.sh: plan mode reads the plan from stdin" >&2
        exit 2
    }
    task="Review this implementation plan BEFORE any code is written. Check it
against the current code: wrong assumptions, call sites it misses, a simpler
approach, risks, and the tests it should include.

PLAN:
$input"
    ;;
diff)
    if [ $# -ge 1 ]; then
        git rev-parse --verify --quiet "$1^{commit}" >/dev/null || {
            echo "review.sh: unknown base revision: $1" >&2
            exit 2
        }
        scope="the commits in $1..HEAD (\`git log --reverse -p $1..HEAD\`) plus any
uncommitted work (\`git status --short\`, \`git diff HEAD\`, and untracked files)"
    else
        scope="the uncommitted work (\`git status --short\`, \`git diff HEAD\`, and
untracked files)"
    fi
    task="Review a finished change: $scope.
Read the surrounding code as needed. Also check that each commit is one
logical change with a Conventional Commits message.

INTENT OF THE CHANGE:
${input:-(not provided; infer it from the commits)}"
    ;;
*)
    usage
    ;;
esac

out=$(mktemp)
log=$(mktemp)
trap 'rm -f "$out" "$log"' EXIT

status=0
printf '%s\n\n%s\n' "$rules" "$task" |
    ASSH_REVIEW=1 codex exec \
        -m "${ASSH_REVIEW_MODEL:-gpt-6.2-sol}" \
        -c "model_reasoning_effort=${ASSH_REVIEW_EFFORT:-high}" \
        -s read-only --ephemeral --color never \
        -o "$out" - >"$log" 2>&1 || status=$?

if [ "$status" -ne 0 ] || [ ! -s "$out" ]; then
    echo "review.sh: codex exited with status $status and produced no usable review:" >&2
    tail -n 20 "$log" >&2
    exit 1
fi
cat "$out"
