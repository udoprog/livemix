---
name: worktree-merge
description: Review the work sitting on one or more worktree branches, land it on main as linear history, then verify the result with targeted tests and the incremental browser suite and fix what the landing broke. Use when asked to incorporate, merge or land worktrees, or to bring branches into main.
---

# Landing a worktree

The work is on branches, one per worktree, and the job is four things in order:
**review it, land it linearly, verify what landed, fix what the landing broke.**
Skipping the review because the branch is a worker's own is the failure this
skill exists to prevent — a branch that passed its own targeted tests can still
break a neighbour it never compiled against.

Arguments name the worktrees or branches to land. With none, land everything
`git worktree list` shows other than the checkout you are in.

## Where you have to be

The main checkout, on `main`, un-isolated. Do not `EnterWorktree` — the point of
this job is to write the shared files, land, and sweep what actually landed
rather than what is on somebody's branch. In this repo that is the lead's role
and the standing authorization for it is in `/livemix-team`.

## 1. Survey before reading any diff

    git worktree list                       # who has a tree, and on what branch
    git status --short                       # the checkout must be clean first
    git log --oneline main..<branch>         # what the branch would bring
    git diff --stat main..<branch>           # and which files it touches
    git -C <worktree> status --short         # work not committed yet

**Two dots, not three.** `main...branch` answers "what happened on the branch
since it diverged", which reads work that *both* sides already have as something
the branch adds; `main..branch` answers "what would this bring". Mapping
conflicts from three-dot output once cost a session's afternoon and produced a
conflict list that was entirely fictional. The two agree only while `main` has
not moved since the branch was cut — which is exactly when you will forget the
difference.

**Uncommitted work in a worktree is not yours to land.** Report it and leave it;
untracked scratch (an `.audit/`, a log, a context dump) is not part of the
branch and does not come along.

**Intersect the file lists before reading anything.** The files two branches both
touch are where every conflict and every silent breakage will be, and knowing
them in advance turns a surprise into an expectation.

## 2. Review, against the rules the branch claims

Read the whole diff of every branch — not the diffstat. For each branch:

- **Check the claim.** A branch converting a widget "per the rule in AGENTS.md"
  is checked by reading that rule, not by trusting the commit message. The rule
  usually also says what the conversion has to carry, and that list is the
  review checklist.
- **An element rename changes what CSS matches, in both directions.** A class
  outranks any number of type selectors, so renaming `button.thing` to
  `toggle.thing` silently drops every `button`-qualified guard — and *adds*
  everything the bare `toggle` element rule says, which a `<button>` never got.
  Grep the stylesheet for both the old element and the new one before believing
  a conversion is cosmetic. Check the specificity arithmetic where it matters:
  `toggle:not(.disabled):hover` (0-2-1) beats `.thing { background: none }`
  (0-1-0), so the hover fill comes back whatever the class says.
- **Then check whether it matters here.** The same conversion inside a
  `display: grid` row makes the inherited `flex: 1` inert, and an inherited hover
  colour is invisible when the wrapper already paints it. Both were real findings
  in this repo's toggle audit and both dissolved on the second look — establish
  that before filing either one.
- **Check the test selectors survive the change.** Attribute-only selectors
  (`[data-test='…']`) live through an element rename; `button[data-test=…]` and
  XPath naming an element do not. One grep settles it.
- **And check what the tests *read*, not only what they select.** A browser
  driver's `is_enabled` is false only for a form control carrying `disabled`,
  so the moment a `<button>` becomes an element of ours every `!enabled()`
  assertion on it becomes unsatisfiable — and every `enabled()` assertion
  becomes unfalsifiable, which is worse, because it passes. Grep the suite for
  the behaviours a native element gave for free (`enabled`, `disabled`,
  `checked`, native focus, form submission) and check the replacement carries
  each one. The house answer is usually an ARIA attribute the component always
  writes, asserted by a helper beside the one that reads `aria-pressed`.
- **A moved control wants its test moved too.** A branch that takes a field out
  of one window and puts it in another has to have rewritten every browser test
  that pressed it where it was.

## 3. Land it, and keep history linear

**Linear, always. No merge commits.** A merge commit here is a commit somebody
has to undo, and it makes `git log` unreadable backwards.

Land the **broad mechanical refactor before the feature branch**. Conflicts then
resolve toward the refactor's vocabulary; the other order reintroduces what the
refactor just removed, one conflict hunk at a time, and it reads as correct.

The first branch fast-forwards:

    git merge --ff-only <branch>

Every branch after it is replayed on top. Cherry-pick from the main checkout,
which leaves the branch where it is — `git rebase <branch>` refuses while that
branch is checked out in a worktree:

    git cherry-pick <merge-base>..<branch>

Get the base from `git merge-base main <branch>` before the first landing, since
`main` moves under you as you go. Resolve, `git add`, `git cherry-pick
--continue`. Then prove it:

    git log --merges <base>..HEAD | wc -l     # must be 0

**If a merge commit has already landed, redo it rather than living with it.**
Save every resolved file to the scratchpad first, `git reset --hard <branch-tip>`
(the merge's own tree, so no file moves), then replay linearly and copy the
resolutions back. The resolutions are the expensive part and they are identical
either way, since both routes resolve the same two versions. This is not a
`git revert` — reverting landed work is forbidden here; this is rewriting local
history that was never pushed.

### The three conflicts to expect

- **`TODO.md`, every time.** Each tree edited it, and the edits are prose about
  the same paragraphs. `git` usually auto-merges them into something that reads
  wrong rather than something that fails to apply, so **read the merged section**
  even when nothing conflicted.
- **Import lists.** Two branches each adding a name to one `use` block. Resolve
  as the union, then let `cargo fmt` re-wrap it — do not hand-align.
- **The same element, changed by both.** One branch converts a press, the other
  adds a sibling beside it. **Take both intents**: the converted element *and*
  the new sibling, wrapped in whatever fragment the second branch introduced.
  Taking one side loses work that passed review.

Resolve source with the editing tools, not with `sed` — a splice over a source
file is how a fix lands on the wrong match.

## 4. Verify what landed, not what was reviewed

    cargo fmt --all -- --check
    cargo check -p <the crate the diffs touched> --all-targets

Then the sweep and the browser suite. In this repo `cli`'s server tests hang on
an upstream busy loop under exactly this kind of load, so the honest sweep names
the gap rather than pretending it is clean:

    cargo test --workspace --exclude cli --exclude e2e -j 4 --no-fail-fast
    cargo test -p e2e                        # writes a session
    cargo test -p e2e -- --last-session      # only what the last run left

**The browser suite is incremental and that is how to run it.** A full run is
about four minutes and writes down what passed; after a fix, `--last-session`
re-runs the handful it left rather than all of them. Run it in the foreground —
it fits inside the command timeout, and polling a log file costs more than
waiting. An interrupted run is not a pass, however many tests were green inside
it.

Long builds and the sweep go in the background; e2e does not.

**Never read a test run's exit code through a pipe.** `cargo test … | tail -60`
exits with `tail`'s status, so a backgrounded run reports success and hands you
sixty lines that happen not to contain the failures. Redirect to a log, echo
`$?` yourself, and count the results:

    cargo test … > run.log 2>&1; echo "EXIT: $?"
    grep -E "^test result" run.log | awk '{p+=$4; f+=$6} END {print p, f}'

This wasted two verification passes in one landing — once on the sweep, once on
the browser suite, which reported green over two real failures.

## 5. Fix what the landing broke, then say what stands

A failure here is usually the seam between two branches that never compiled
together — neither branch's own tests could have caught it, so it is the
landing's fault and the landing's to fix. Fix it forward, on `main`. **Fold the
fix into the commit it repairs** (`git commit --fixup <sha>`, then
`git rebase --autosquash <sha>^`) so the history does not read as half repairs;
`--autosquash main` silently folds nothing when the target is already an
ancestor of `main`, so aim the rebase at the target's own parent and check the
log rather than the exit code.

Then, as the writer of the shared files:

- **Prune what landed.** An item whose work is in `git log` comes off the list,
  header *and* body — scoping prose that outlives its ticked box reads as an open
  queue and gets done twice.
- **Re-cite by function, not by line.** A wide landing invalidates every line
  number in `TODO.md` at once. `render.rs:405` is a lie the moment anything above
  it grows; name the function.
- **File what the landing revealed.** A shape the merged branches added that the
  standing audit item was already about belongs on that item, while you are the
  one person who has both diffs in mind.

## What not to do

- **Do not tell the workers you merged.** Merge and move on; the report goes to
  the user. A worker that is told to rebase onto a merge it did not ask about
  reports back about a tree nobody is waiting on.
- **Do remove the worktrees**, once you have proved per worktree that the branch
  is an ancestor of `main` and the tree is clean. `git worktree remove` then
  `git branch -d` — `-d` and never `-D`, so a branch that is not really merged
  refuses rather than vanishing. Leaving stale worktrees on the list is not
  tidiness the user wants to do themselves.
- **Do not push anything.** An origin exists and is never written to. Hand over
  branch names and SHAs.
- **Do not widen the landing into a cleanup.** What the branches did is the
  deliverable; a problem you find in passing goes on `TODO.md` under *New tasks*.
