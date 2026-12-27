// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The history next to what `git log` says of the same repository, and the lines beside it.

use super::super::graph::{Course, Row, rows};
use super::super::tests::{git, write};
use super::*;
use crate::fs::RealFs;

const ALL: usize = 1000;

/// A commit in `dir` with the message `message`, `minute` minutes after a fixed date.
fn commit(dir: &Path, message: &str, minute: u32) {
    write(dir, &format!("{message}.txt"), message);
    git(dir, &["add", "."]);
    let date = format!("2026-01-02T03:{minute:02}:00+0900");
    commit_at(dir, &["commit", "-q", "-m", message], &date);
}

fn merge(dir: &Path, branches: &[&str], message: &str, minute: u32) {
    let date = format!("2026-01-02T03:{minute:02}:00+0900");
    let args = [&["merge", "-q", "--no-ff", "-m", message], branches].concat();
    commit_at(dir, &args, &date);
}

fn commit_at(dir: &Path, args: &[&str], date: &str) {
    let made = std::process::Command::new("git")
        .args(["-c", "user.name=書く 人", "-c", "user.email=a@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", dir.join("no-such-file"))
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .status()
        .unwrap();
    assert!(made.success(), "git {args:?}");
}

/// `one` - `two` - `three` - `Merge side` - `four` on `main`, with `side one` and `side two` made
/// from `one` and merged.
fn repository() -> tempfile::TempDir {
    let made = tempfile::tempdir().unwrap();
    let dir = made.path();
    git(dir, &["init", "-q", "-b", "main"]);
    commit(dir, "one", 1);
    git(dir, &["checkout", "-q", "-b", "side"]);
    commit(dir, "side one", 2);
    git(dir, &["checkout", "-q", "main"]);
    commit(dir, "two", 3);
    git(dir, &["checkout", "-q", "side"]);
    commit(dir, "side two", 4);
    git(dir, &["checkout", "-q", "main"]);
    commit(dir, "three", 5);
    merge(dir, &["side"], "Merge side", 6);
    commit(dir, "four", 7);
    made
}

fn read_new(dir: &Path, limit: usize) -> History {
    let place = place(&RealFs, dir).unwrap().expect("a repository");
    read(&RealFs, &place, limit, &History::default(), &|| false)
        .unwrap()
        .expect("nothing was read before")
}

fn summaries(history: &History) -> Vec<&str> {
    let commits = history.commits.iter();
    commits.map(|commit| commit.summary.as_str()).collect()
}

/// `history` has what `git log` says, in the same order.
fn assert_as_git_says(dir: &Path, history: &History) {
    let log = git(
        dir,
        &["log", "--topo-order", "--format=%H|%P|%an|%at|%s", "HEAD"],
    );
    let ours: Vec<String> = history
        .commits
        .iter()
        .map(|commit| {
            let parents: Vec<_> = commit.parents.iter().map(CommitId::hex).collect();
            let time = commit.time.duration_since(UNIX_EPOCH).unwrap().as_secs();
            format!(
                "{}|{}|{}|{time}|{}",
                commit.id.hex(),
                parents.join(" "),
                commit.author,
                commit.summary
            )
        })
        .collect();
    assert_eq!(ours, log.lines().collect::<Vec<_>>());
}

#[test]
fn the_history_is_what_git_says() {
    let made = repository();
    let dir = made.path();
    let history = read_new(dir, ALL);
    let order = [
        "four",
        "Merge side",
        "side two",
        "side one",
        "three",
        "two",
        "one",
    ];
    assert_eq!(summaries(&history), order);
    assert_as_git_says(dir, &history);
    assert!(!history.more);
    // From a folder in it, and once the commits are packed.
    git(dir, &["gc", "-q"]);
    write(dir, "below/deep/a.txt", "a");
    let packed = read_new(&dir.join("below").join("deep"), ALL);
    assert_eq!(packed.commits, history.commits);
}

#[test]
fn the_repository_this_is_in_is_as_git_says() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Not in a source archive, nor where only the last commit was fetched.
    let Ok(Some(place)) = place(&RealFs, dir) else {
        return;
    };
    let read = read(&RealFs, &place, 300, &History::default(), &|| false);
    let history = read.unwrap().unwrap();
    assert!(!history.commits.is_empty());
    for (row, commit) in rows(&history.commits).iter().zip(&history.commits) {
        let started = |line: &&super::super::graph::Line| matches!(line.course, Course::From(_));
        assert_eq!(
            row.lines.iter().filter(started).count(),
            commit.parents.len()
        );
    }
}

#[test]
fn only_as_many_as_asked_for_are_read() {
    let made = repository();
    let dir = made.path();
    let place = place(&RealFs, dir).unwrap().unwrap();
    let first = read_new(dir, 4);
    assert_eq!(
        summaries(&first),
        ["four", "Merge side", "side two", "three"]
    );
    assert!(first.more);
    // The same again tells that nothing changed, and more are added to what is there.
    let again = read(&RealFs, &place, 4, &first, &|| false).unwrap();
    assert!(again.is_none());
    let more = read(&RealFs, &place, ALL, &first, &|| false).unwrap();
    let more = more.unwrap();
    assert_as_git_says(dir, &more);
    assert!(Arc::ptr_eq(&more.commits[0], &first.commits[0]));
    // Nobody waits any more.
    assert!(read(&RealFs, &place, ALL, &History::default(), &|| true).is_err());
}

#[test]
fn branches_and_tags_are_at_their_commits() {
    let made = repository();
    let dir = made.path();
    let four = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["tag", "plain", "side"]);
    git(dir, &["tag", "-a", "-m", "told", "v1.0", "HEAD~1"]);
    git(dir, &["update-ref", "refs/remotes/origin/team/x", "side"]);
    git(
        dir,
        &["symbolic-ref", "refs/remotes/origin/HEAD", "refs/heads/x"],
    );
    let told = |history: &History| {
        let mut all = Vec::new();
        for commit in &history.commits {
            for of in history.refs.get(&commit.id).into_iter().flatten() {
                all.push((commit.summary.clone(), of.kind, of.name.clone()));
            }
        }
        all
    };
    let want = [
        ("four", RefKind::Current, "main"),
        ("Merge side", RefKind::Tag, "v1.0"),
        ("side two", RefKind::Branch, "side"),
        ("side two", RefKind::Remote, "origin/team/x"),
        ("side two", RefKind::Tag, "plain"),
    ]
    .map(|(at, kind, name)| (at.to_owned(), kind, name.to_owned()));
    let place = place(&RealFs, dir).unwrap().unwrap();
    let history = read_new(dir, ALL);
    assert_eq!(told(&history), want);
    git(dir, &["pack-refs", "--all"]);
    assert_eq!(told(&read_new(dir, ALL)), want);
    // A branch that moved is seen, though no commit is new.
    git(dir, &["branch", "-f", "side", four.trim()]);
    let moved = read(&RealFs, &place, ALL, &history, &|| false);
    let moved = told(&moved.unwrap().expect("a branch moved"));
    assert!(moved.contains(&("four".to_owned(), RefKind::Branch, "side".to_owned())));
    // On no branch, none is the current one.
    git(dir, &["checkout", "-q", "--detach", "HEAD~1"]);
    let detached = read_new(dir, ALL);
    assert_eq!(summaries(&detached)[0], "Merge side");
    assert!(
        told(&detached)
            .iter()
            .all(|(_, kind, _)| *kind != RefKind::Current)
    );
}

#[test]
fn repositories_of_every_kind_are_read() {
    let made = repository();
    let dir = made.path();
    // A further working copy, on a branch of its own.
    let around = tempfile::tempdir().unwrap();
    let further = around.path().join("further");
    let path = further.to_str().unwrap();
    git(dir, &["worktree", "add", "-q", "-b", "other", path, "side"]);
    let history = read_new(&further, ALL);
    assert_eq!(summaries(&history), ["side two", "side one", "one"]);
    assert_eq!(history.refs[&history.commits[0].id][0].name, "other");
    // One with only the latest commits.
    let short = around.path().join("short");
    let from = format!("file://{}", dir.to_str().unwrap().replace('\\', "/"));
    let to = short.to_str().unwrap();
    git(dir, &["clone", "-q", "--depth", "2", &from, to]);
    let history = read_new(&short, ALL);
    assert_as_git_says(&short, &history);
    assert!(!history.more);
    // One without a commit, and none at all.
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(place(&RealFs, empty.path()), Ok(None));
    git(empty.path(), &["init", "-q"]);
    assert!(read_new(empty.path(), ALL).commits.is_empty());
    // Ids of the longer kind.
    let long = tempfile::tempdir().unwrap();
    git(
        long.path(),
        &["init", "-q", "-b", "main", "--object-format=sha256"],
    );
    commit(long.path(), "one", 1);
    commit(long.path(), "two", 2);
    assert_as_git_says(long.path(), &read_new(long.path(), ALL));
}

#[test]
fn a_commit_is_read_whatever_it_has() {
    let id = CommitId(Oid::from_bytes(&[1; 20]).unwrap());
    let parent = "2".repeat(40);
    let text = format!(
        "tree {parent}\nparent {parent}\nparent {parent}\nauthor A <b> C <d@e> -10 +0000\n\
         committer X <y> 20 +0000\ngpgsig -----BEGIN\n parent {parent}\n \n\n\nFirst \r\n\r\nMore\n"
    );
    let commit = parsed(id, text.as_bytes()).unwrap();
    assert_eq!(commit.parents.len(), 1);
    assert_eq!(commit.author, "A");
    assert_eq!(commit.time, UNIX_EPOCH - Duration::from_secs(10));
    assert_eq!(commit.committed, 20);
    assert_eq!(commit.summary, "First");
    assert_eq!(commit.message, "First \n\nMore");
    // No message, no author, bytes that are no text.
    let bare = parsed(id, b"tree 1\n").unwrap();
    assert!(bare.summary.is_empty() && bare.author.is_empty());
    let odd = parsed(id, b"author \xff <> x\n\n\xff\xfe").unwrap();
    assert_eq!(odd.summary, "\u{fffd}\u{fffd}");
}

/// Commits by letter, each with its parents: `"ab"` is `a`, made from `b`.
fn graph(commits: &[&str]) -> Vec<Row> {
    let id = |letter: u8| CommitId(Oid::from_bytes(&[letter; 20]).unwrap());
    let commits: Vec<_> = commits
        .iter()
        .map(|commit| {
            let (of, parents) = commit.as_bytes().split_first().unwrap();
            Arc::new(Commit {
                id: id(*of),
                parents: parents.iter().map(|parent| id(*parent)).collect(),
                author: String::new(),
                time: UNIX_EPOCH,
                summary: String::new(),
                message: String::new(),
                committed: 0,
            })
        })
        .collect();
    rows(&commits)
}

/// The rows' columns, and their lines with the colors.
fn drawn(rows: &[Row]) -> Vec<(usize, Vec<(Course, usize)>)> {
    let lines = |row: &Row| row.lines.iter().map(|l| (l.course, l.color)).collect();
    rows.iter().map(|row| (row.column, lines(row))).collect()
}

#[test]
fn a_merged_branch_has_a_line_of_its_own() {
    use Course::{From, Into, Past};
    // `m` merges `s`, which was made from `b`, into `a`.
    let rows = graph(&["mas", "sb", "ab", "b"]);
    assert_eq!(
        drawn(&rows),
        [
            (0, vec![(From(0), 0), (From(1), 1)]),
            (1, vec![(Past(0, 0), 0), (Into(1), 1), (From(1), 1)]),
            (0, vec![(Into(0), 0), (From(0), 0), (Past(1, 1), 1)]),
            (0, vec![(Into(0), 0), (Into(1), 1)]),
        ]
    );
    let widths: Vec<_> = rows.iter().map(|row| row.width).collect();
    assert_eq!(widths, [2, 2, 2, 2]);
}

#[test]
fn lines_move_over_when_one_left_of_them_ends() {
    use Course::{From, Into, Past};
    // `o` merges two others; `x` is a first commit of its own, so its line ends.
    let rows = graph(&["oaxy", "yb", "x", "ab", "b"]);
    assert_eq!(rows[0].width, 3);
    assert_eq!(
        drawn(&rows)[2],
        (1, vec![(Past(0, 0), 0), (Into(1), 1), (Past(2, 1), 2)])
    );
    // A second merge of a branch meets the line that is on its way already.
    let rows = graph(&["mns", "nas", "s", "a"]);
    let second = &drawn(&rows)[1];
    assert_eq!(
        second.1,
        [(Into(0), 0), (From(0), 0), (Past(1, 1), 1), (From(1), 1)]
    );
    // One to a commit that wasn't read runs on.
    let rows = graph(&["az", "b"]);
    assert!(drawn(&rows)[1].1.contains(&(Past(0, 0), 0)));
}

/// The files of each commit of `history` are what `git` says.
fn assert_files_as_git_says(dir: &Path, history: &History) {
    let place = place(&RealFs, dir).unwrap().unwrap();
    for commit in &history.commits {
        let id = commit.id.hex();
        let parent = commit.parents.first().map(CommitId::hex);
        let mut args = vec!["-c", "core.quotepath=false", "diff-tree", "-r", "-M100%"];
        args.extend(["--no-commit-id", "--name-status", "--root"]);
        args.extend(parent.as_deref());
        args.push(&id);
        let said = git(dir, &args);
        let mut said: Vec<_> = said.lines().map(str::to_owned).collect();
        let ours = changed_files(&RealFs, &place, commit.id, &|| false).unwrap();
        let mut ours: Vec<_> = ours
            .iter()
            .map(|file| match &file.change {
                Change::Added => format!("A\t{}", file.path),
                Change::Modified => format!("M\t{}", file.path),
                Change::Deleted => format!("D\t{}", file.path),
                Change::Renamed(from) => format!("R100\t{from}\t{}", file.path),
            })
            .collect();
        said.sort_unstable();
        ours.sort_unstable();
        assert_eq!(ours, said, "{}", commit.summary);
    }
}

#[test]
fn the_files_of_a_commit_are_what_git_says() {
    let made = repository();
    let dir = made.path();
    write(dir, "a/deep/one.txt", "1");
    write(dir, "a/deep/two.txt", "2");
    write(dir, "a/書類.txt", "3");
    write(dir, "gone.txt", "4");
    write(dir, "becomes", "a file");
    commit(dir, "many", 8);
    write(dir, "a/deep/one.txt", "1, changed");
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    // One moved with its name, one renamed, and a file that makes way for a folder.
    std::fs::create_dir(dir.join("b")).unwrap();
    std::fs::rename(dir.join("a/deep/two.txt"), dir.join("b/two.txt")).unwrap();
    std::fs::rename(dir.join("a/書類.txt"), dir.join("a/文書.txt")).unwrap();
    std::fs::remove_file(dir.join("becomes")).unwrap();
    write(dir, "becomes/a folder.txt", "5");
    commit(dir, "changes", 9);
    git(dir, &["update-index", "--chmod=+x", "one.txt"]);
    let date = "2026-01-02T03:10:00+0900";
    commit_at(dir, &["commit", "-q", "-m", "can be run"], date);
    commit_at(
        dir,
        &["commit", "-q", "--allow-empty", "-m", "nothing"],
        date,
    );
    let history = read_new(dir, ALL);
    assert_eq!(history.commits.len(), 11);
    assert_files_as_git_says(dir, &history);
    let files = |at: usize| {
        let place = place(&RealFs, dir).unwrap().unwrap();
        changed_files(&RealFs, &place, history.commits[at].id, &|| false).unwrap()
    };
    assert!(files(0).is_empty());
    assert_eq!(files(2).len(), 7, "{:?}", files(2));
    git(dir, &["gc", "-q"]);
    assert_files_as_git_says(dir, &history);
}

#[test]
fn files_next_to_a_commit_the_repository_doesnt_have_arent_told() {
    let made = repository();
    let copies = tempfile::tempdir().unwrap();
    let from = format!("file://{}", made.path().display()).replace('\\', "/");
    git(
        copies.path(),
        &["clone", "-q", "--depth", "2", &from, "copy"],
    );
    let dir = copies.path().join("copy");
    let history = read_new(&dir, ALL);
    let place = place(&RealFs, &dir).unwrap().unwrap();
    let files = |at: usize| changed_files(&RealFs, &place, history.commits[at].id, &|| false);
    assert_eq!(files(0).unwrap().len(), 1);
    assert!(files(history.commits.len() - 1).is_err());
    let first = history.commits[0].id;
    assert!(changed_files(&RealFs, &place, first, &|| true).is_err());
}

#[test]
fn the_files_of_the_repository_this_is_in_are_as_git_says() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    // Not in a source archive, nor where only the last commits were fetched.
    let Ok(Some(place)) = place(&RealFs, dir) else {
        return;
    };
    if place.shared.join("shallow").exists() {
        return;
    }
    let read = read(&RealFs, &place, 25, &History::default(), &|| false);
    assert_files_as_git_says(&place.root, &read.unwrap().unwrap());
}

#[test]
fn lines_run_on_below_a_commit() {
    let made = repository();
    let rows = rows(&read_new(made.path(), ALL).commits);
    for pair in rows.windows(2) {
        // Each line that leaves a row comes into the next one.
        let mut leave: Vec<_> = pair[0].below().iter().map(|line| line.course).collect();
        let mut come: Vec<_> = pair[1]
            .lines
            .iter()
            .filter_map(|line| match line.course {
                Course::Past(at, _) | Course::Into(at) => Some(Course::Past(at, at)),
                Course::From(_) => None,
            })
            .collect();
        for lines in [&mut leave, &mut come] {
            lines.sort_by_key(|course| format!("{course:?}"));
        }
        assert_eq!(leave, come);
    }
    assert!(rows.last().unwrap().below().is_empty());
}
