// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The commits of the branch a Git working copy is on, for the preview pane's history.
//!
//! Read from the repository's own files, as the marks are (see [`super`]): `git` is never run.
//! Only what the branch has is read, the latest commits first and no more than asked for. They
//! come in the order `git log --topo-order` has them: a commit before its parents, and the
//! commits of a merged branch together.
//!
//! Everything here reads the disk: background threads only.

#[cfg(test)]
mod tests;

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::git::{Last, Oid, SHA1, SHA256, last_commit, setting};
use super::objects::{FOLDER, Kind, Objects, TreeItem};
use super::{Records, Unread, led, may_be_top, read_if_there, working_copy};
use crate::fs::Fs;

/// Most tags read that say more than which commit they are of: each is an object of its own.
const MAX_TAG_OBJECTS: usize = 2000;
/// How deep the names of branches and tags go (`team/feature/x`).
const MAX_NAME_DEPTH: usize = 16;

/// A commit's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CommitId(Oid);

impl CommitId {
    /// The id as Git writes it.
    pub fn hex(&self) -> String {
        self.0.hex()
    }

    /// Its first characters, as Git shortens it.
    pub fn short(&self) -> String {
        let mut hex = self.hex();
        hex.truncate(8);
        hex
    }
}

/// One commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    /// Its id.
    pub id: CommitId,
    /// The commits it was made from: two or more for a merge, none for the first one.
    pub parents: Vec<CommitId>,
    /// Who wrote it.
    pub author: String,
    /// When it was written.
    pub time: SystemTime,
    /// The first line of the message.
    pub summary: String,
    /// The whole message.
    pub message: String,
    /// When it was put in the repository, in seconds since 1970: what the commits are ordered by.
    committed: i64,
}

/// What a commit did to a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// It is new.
    Added,
    /// It has other contents, or became another kind of file.
    Modified,
    /// It is gone.
    Deleted,
    /// It was at this path before, with the same contents.
    Renamed(String),
}

/// A file a commit changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedFile {
    /// Its path from the top of the working copy, with `/` between folders; the one it had, when
    /// it is gone.
    pub path: String,
    /// What was done to it.
    pub change: Change,
}

/// What a name in a repository is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RefKind {
    /// The branch the working copy is on.
    Current,
    /// Another branch of this repository.
    Branch,
    /// A branch of another repository, as it was when last asked.
    Remote,
    /// A tag.
    Tag,
}

/// A branch or tag.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    /// What it is.
    pub kind: RefKind,
    /// Its name, without what tells its kind: `main`, `origin/main`, `v1.0`.
    pub name: String,
}

/// Where a repository's history is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The top of the working copy.
    pub root: PathBuf,
    /// Its own records.
    pub records: PathBuf,
    /// Where its objects and branches are: a further working copy shares them.
    pub shared: PathBuf,
}

/// The commits of a branch, the latest first.
#[derive(Clone, Debug, Default)]
pub struct History {
    /// Every commit before its parents.
    pub commits: Vec<Arc<Commit>>,
    /// The branches and tags at each commit, the current branch first.
    pub refs: HashMap<CommitId, Vec<Ref>>,
    /// There are older ones, not read.
    pub more: bool,
    /// What the names led to, and how many commits were asked for.
    state: Option<(Names, usize)>,
}

/// Where the branches and tags are.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Names {
    /// The branch the working copy is on; `None` on no branch.
    current: Option<String>,
    head: Option<Oid>,
    /// All names (`refs/heads/main`) in order, with what each leads to: a commit, or a tag's own
    /// object.
    all: Vec<(String, Oid)>,
    /// The commits of the tags that have an object of their own, as far as the names tell.
    peeled: HashMap<Oid, Oid>,
}

/// Where the history of the folder `dir` is; `None` when it is in no Git working copy.
pub fn place(fs: &dyn Fs, dir: &Path) -> Result<Option<Place>, Unread> {
    let Some((root, Records::Git(records))) = working_copy(fs, dir)? else {
        return Ok(None);
    };
    let shared = match read_if_there(fs, &records.join("commondir"))? {
        Some(to) => std::str::from_utf8(&to)
            .ok()
            .and_then(|to| led(&root, &records, to.trim())),
        None => Some(records.clone()),
    };
    Ok(shared.map(|shared| Place {
        root,
        records,
        shared,
    }))
}

/// Reads the last `limit` commits at `place`. `before`: what was read there already, whose commits
/// aren't read again; `None` is returned when nothing changed since. `stale` ends the read, with
/// an error, once it says that nobody waits any more.
pub fn read(
    fs: &dyn Fs,
    place: &Place,
    limit: usize,
    before: &History,
    stale: &dyn Fn() -> bool,
) -> Result<Option<History>, Unread> {
    let config = read_if_there(fs, &place.shared.join("config"))?
        .map_or_default(|text| String::from_utf8_lossy(&text).into_owned());
    let names = names(fs, place, &config)?;
    let read_for = Some((names, limit));
    if before.state == read_for {
        return Ok(None);
    }
    let Some((names, _)) = &read_for else {
        return Err(Unread);
    };
    let long = setting(&config, "extensions", "objectformat").is_some_and(|kind| kind == "sha256");
    let width = if long { SHA256 } else { SHA1 };
    let objects = place.shared.join("objects");
    let mut objects = Objects::open(fs, &place.root, objects, width).ok_or(Unread)?;
    let mut history = History::default();
    if let Some(head) = names.head {
        let mut walk = Walk {
            objects: &mut objects,
            // Where a repository that has only the latest commits ends.
            ends: read_if_there(fs, &place.shared.join("shallow"))?
                .map_or_default(|text| ids(&String::from_utf8_lossy(&text))),
            known: before.commits.iter().map(|c| (c.id, c)).collect(),
        };
        (history.commits, history.more) = walk.read(CommitId(head), limit, stale)?;
        history.refs = refs(names, &history.commits, &mut objects);
    }
    history.state = read_for;
    Ok(Some(history))
}

/// The files the commit `id` changed, by path: what differs from its first parent, so for a merge
/// what it brought in. All its files for the first commit. An error when that can't be told, as
/// when the repository doesn't have the parent, or `stale` says that nobody waits any more.
pub fn changed_files(
    fs: &dyn Fs,
    place: &Place,
    id: CommitId,
    stale: &dyn Fn() -> bool,
) -> Result<Vec<ChangedFile>, Unread> {
    let folder = place.shared.join("objects");
    let width = id.0.bytes().len();
    let mut objects = Objects::open(fs, &place.root, folder, width).ok_or(Unread)?;
    let Some((Kind::Commit, bytes)) = objects.read(id.0) else {
        return Err(Unread);
    };
    let commit = parsed(id, &bytes).ok_or(Unread)?;
    let new = objects.tree_of_commit(id.0).ok_or(Unread)?;
    let old = match commit.parents.first() {
        Some(parent) => Some(objects.tree_of_commit(parent.0).ok_or(Unread)?),
        None => None,
    };
    let mut files = Vec::new();
    let (mut added, mut deleted) = (Vec::new(), Vec::new());
    // The folders that differ: the path, with a `/` at its end, and what it was and is.
    let mut folders = vec![(String::new(), old, Some(new))];
    while let Some((path, old, new)) = folders.pop() {
        if stale() {
            return Err(Unread);
        }
        if old == new {
            continue;
        }
        let mut items: BTreeMap<String, [Option<(u32, Oid)>; 2]> = BTreeMap::new();
        for (side, oid) in [old, new].into_iter().enumerate() {
            for item in match oid {
                Some(oid) => objects.tree(oid).ok_or(Unread)?,
                None => Vec::new(),
            } {
                let TreeItem { mode, name, oid } = item;
                items.entry(name).or_default()[side] = Some((mode, oid));
            }
        }
        for (name, sides) in items {
            let path = format!("{path}{name}");
            let is_folder = |(mode, _): &(u32, Oid)| *mode == FOLDER;
            let [was, is] = sides.map(|side| {
                side.filter(|item| !is_folder(item))
                    .map(|(mode, oid)| (kind_of(mode), oid))
            });
            match (was, is) {
                (Some(was), Some(is)) if was != is => files.push(ChangedFile {
                    path: path.clone(),
                    change: Change::Modified,
                }),
                (Some((_, oid)), None) => deleted.push((path.clone(), oid)),
                (None, Some((_, oid))) => added.push((path.clone(), oid)),
                _ => {}
            }
            let [was, is] = sides.map(|side| side.filter(is_folder).map(|(_, oid)| oid));
            if was != is {
                folders.push((format!("{path}/"), was, is));
            }
        }
    }
    files.extend(moved(added, deleted));
    files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(files)
}

/// What kind of file `mode` says: of a plain one only whether it can be run, as Git itself does.
const fn kind_of(mode: u32) -> u32 {
    if mode & 0o170_000 == 0o100_000 {
        0o100_000 | (mode & 0o100)
    } else {
        mode
    }
}

/// The files that came and went. One that came with the contents of one that went is that one,
/// renamed or moved; of several, the one of the same name.
fn moved(added: Vec<(String, Oid)>, deleted: Vec<(String, Oid)>) -> Vec<ChangedFile> {
    let name = |path: &str| path.rsplit('/').next().map(str::to_owned);
    let mut gone: HashMap<Oid, Vec<String>> = HashMap::new();
    for (path, oid) in deleted {
        gone.entry(oid).or_default().push(path);
    }
    // Those that kept their name choose first.
    let mut from: Vec<Option<String>> = vec![None; added.len()];
    for same_name in [true, false] {
        for ((path, oid), from) in added.iter().zip(&mut from) {
            if from.is_none()
                && let Some(gone) = gone.get_mut(oid)
                && let Some(at) = gone
                    .iter()
                    .position(|gone| !same_name || name(gone) == name(path))
            {
                *from = Some(gone.remove(at));
            }
        }
    }
    let came = added
        .into_iter()
        .zip(from)
        .map(|((path, _), from)| ChangedFile {
            path,
            change: from.map_or(Change::Added, Change::Renamed),
        });
    let went = gone.into_values().flatten().map(|path| ChangedFile {
        path,
        change: Change::Deleted,
    });
    came.chain(went).collect()
}

fn ids(text: &str) -> HashSet<Oid> {
    text.lines()
        .filter_map(|line| Oid::from_hex(line.trim()))
        .collect()
}

/// The names of the repository, and what they lead to.
fn names(fs: &dyn Fs, place: &Place, config: &str) -> Result<Names, Unread> {
    let head = match last_commit(fs, &place.root, &place.records, &place.shared, config) {
        Some(Last::Commit(oid)) => Some(oid),
        Some(Last::None) => None,
        None => return Err(Unread),
    };
    let current = fs
        .read(&place.records.join("HEAD"), u64::MAX)
        .ok()
        .and_then(|text| {
            let text = String::from_utf8_lossy(&text).into_owned();
            Some(text.strip_prefix("ref:")?.trim().to_owned())
        });
    // Those in the one file, then those in files of their own, which are newer.
    let mut all = HashMap::new();
    let mut peeled = HashMap::new();
    let packed = read_if_there(fs, &place.shared.join("packed-refs"))?.unwrap_or_default();
    let mut last = None;
    for line in String::from_utf8_lossy(&packed).lines() {
        if let Some(commit) = line.strip_prefix('^') {
            // The commit of the tag in the line before.
            if let (Some(tag), Some(commit)) = (last, Oid::from_hex(commit.trim())) {
                peeled.insert(tag, commit);
            }
        } else if let Some((id, name)) = line.split_once(' ')
            && let Some(id) = Oid::from_hex(id)
        {
            last = Some(id);
            all.insert(name.trim().to_owned(), id);
        }
    }
    for kind in ["heads", "remotes", "tags"] {
        let folder = place.shared.join("refs").join(kind);
        loose(fs, &folder, &format!("refs/{kind}"), 0, &mut all);
    }
    let mut all: Vec<_> = all.into_iter().collect();
    all.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(Names {
        current,
        head,
        all,
        peeled,
    })
}

/// The names below `folder`, called `name`, each a file with the id.
fn loose(fs: &dyn Fs, folder: &Path, name: &str, depth: usize, all: &mut HashMap<String, Oid>) {
    let Ok(listing) = fs.read_dir(folder) else {
        return;
    };
    for entry in listing.flatten() {
        let (path, name) = (folder.join(&*entry.name), format!("{name}/{}", entry.name));
        if may_be_top(&entry) {
            if depth < MAX_NAME_DEPTH {
                loose(fs, &path, &name, depth + 1, all);
            }
        } else if !entry.is_dir_like()
            && !entry.is_cloud_placeholder()
            // One that names another (`origin/HEAD`) says nothing new.
            && let Some(id) = fs
                .read(&path, 4096)
                .ok()
                .and_then(|text| Oid::from_hex(std::str::from_utf8(&text).ok()?.trim()))
        {
            all.insert(name, id);
        }
    }
}

/// The names at each of `commits`.
fn refs(
    names: &Names,
    commits: &[Arc<Commit>],
    objects: &mut Objects<'_>,
) -> HashMap<CommitId, Vec<Ref>> {
    let shown: HashSet<Oid> = commits.iter().map(|commit| commit.id.0).collect();
    let mut found: HashMap<CommitId, Vec<Ref>> = HashMap::new();
    let mut read = 0;
    for (name, id) in &names.all {
        let (kind, short) = if let Some(short) = name.strip_prefix("refs/heads/") {
            let current = names.current.as_ref() == Some(name);
            let kind = if current {
                RefKind::Current
            } else {
                RefKind::Branch
            };
            (kind, short)
        } else if let Some(short) = name.strip_prefix("refs/remotes/") {
            (RefKind::Remote, short)
        } else if let Some(short) = name.strip_prefix("refs/tags/") {
            (RefKind::Tag, short)
        } else {
            continue;
        };
        let mut at = names.peeled.get(id).copied().unwrap_or(*id);
        if kind == RefKind::Tag && !shown.contains(&at) && !names.peeled.contains_key(id) {
            if read == MAX_TAG_OBJECTS {
                continue;
            }
            read += 1;
            match tagged(objects, at) {
                Some(commit) => at = commit,
                None => continue,
            }
        }
        if shown.contains(&at) {
            found.entry(CommitId(at)).or_default().push(Ref {
                kind,
                name: short.to_owned(),
            });
        }
    }
    for refs in found.values_mut() {
        refs.sort_by_key(|of| of.kind);
    }
    found
}

/// What the tag object `oid` is of; `None` when it is no tag's.
fn tagged(objects: &mut Objects<'_>, oid: Oid) -> Option<Oid> {
    let (Kind::Tag, bytes) = objects.read(oid)? else {
        return None;
    };
    let line = bytes.split(|&b| b == b'\n').next()?;
    Oid::from_hex(std::str::from_utf8(line.strip_prefix(b"object ")?).ok()?)
}

struct Walk<'w, 'a> {
    objects: &'w mut Objects<'a>,
    /// The commits whose parents the repository doesn't have.
    ends: HashSet<Oid>,
    known: HashMap<CommitId, &'w Arc<Commit>>,
}

impl Walk<'_, '_> {
    fn commit(&mut self, id: CommitId) -> Option<Arc<Commit>> {
        if let Some(known) = self.known.get(&id) {
            return Some(Arc::clone(known));
        }
        let (Kind::Commit, bytes) = self.objects.read(id.0)? else {
            return None;
        };
        let mut commit = parsed(id, &bytes)?;
        if self.ends.contains(&id.0) {
            commit.parents.clear();
        }
        Some(Arc::new(commit))
    }

    /// The last `limit` commits `head` was made from, itself included, and whether there are more.
    fn read(
        &mut self,
        head: CommitId,
        limit: usize,
        stale: &dyn Fn() -> bool,
    ) -> Result<(Vec<Arc<Commit>>, bool), Unread> {
        let first = self.commit(head).ok_or(Unread)?;
        let mut found: Vec<Arc<Commit>> = Vec::new();
        let mut seen = HashSet::from([head]);
        // The latest first, and of the same date the one come across first.
        let mut next = BinaryHeap::from([(first.committed, Reverse(0_usize))]);
        let mut waiting = HashMap::from([(0_usize, first)]);
        let mut count = 1;
        let mut lost = HashSet::new();
        while found.len() < limit
            && let Some((_, Reverse(at))) = next.pop()
        {
            if stale() {
                return Err(Unread);
            }
            let Some(commit) = waiting.remove(&at) else {
                continue;
            };
            for parent in &commit.parents {
                if !seen.insert(*parent) {
                    continue;
                }
                let Some(parent_commit) = self.commit(*parent) else {
                    lost.insert(*parent);
                    continue;
                };
                next.push((parent_commit.committed, Reverse(count)));
                waiting.insert(count, parent_commit);
                count += 1;
            }
            found.push(commit);
        }
        if !lost.is_empty() {
            // The line to one that can't be read would lead nowhere.
            log::info!("{} commits of the history can't be read", lost.len());
            for commit in &mut found {
                if commit.parents.iter().any(|parent| lost.contains(parent)) {
                    Arc::make_mut(commit)
                        .parents
                        .retain(|parent| !lost.contains(parent));
                }
            }
        }
        Ok((in_order(found, head), !waiting.is_empty()))
    }
}

/// `commits` with each before its parents, starting from `head`, and what a merge brought in right
/// below it.
fn in_order(commits: Vec<Arc<Commit>>, head: CommitId) -> Vec<Arc<Commit>> {
    let mut children: HashMap<CommitId, usize> = HashMap::new();
    for commit in &commits {
        for parent in &commit.parents {
            *children.entry(*parent).or_default() += 1;
        }
    }
    let mut left: HashMap<CommitId, Arc<Commit>> = commits
        .into_iter()
        .map(|commit| (commit.id, commit))
        .collect();
    let mut ordered = Vec::with_capacity(left.len());
    let mut next = vec![head];
    while let Some(id) = next.pop() {
        let Some(commit) = left.remove(&id) else {
            continue;
        };
        for parent in &commit.parents {
            if let Some(count) = children.get_mut(parent) {
                *count -= 1;
                if *count == 0 {
                    next.push(*parent);
                }
            }
        }
        ordered.push(commit);
    }
    ordered
}

/// The commit `id` from its object.
fn parsed(id: CommitId, bytes: &[u8]) -> Option<Commit> {
    let end = memchr::memmem::find(bytes, b"\n\n").unwrap_or(bytes.len());
    let mut parents = Vec::new();
    let mut author = None;
    let mut committed = None;
    for line in bytes[..end].split(|&b| b == b'\n') {
        if let Some(parent) = line.strip_prefix(b"parent ") {
            let parent = CommitId(Oid::from_hex(std::str::from_utf8(parent).ok()?)?);
            // A broken tool may name one twice.
            if !parents.contains(&parent) {
                parents.push(parent);
            }
        } else if let Some(who) = line.strip_prefix(b"author ") {
            author.get_or_insert_with(|| signed(who));
        } else if let Some(who) = line.strip_prefix(b"committer ") {
            committed.get_or_insert_with(|| signed(who).1);
        }
    }
    let (author, written) = author.unwrap_or_default();
    let message = String::from_utf8_lossy(bytes.get(end + 2..).unwrap_or_default());
    let message = message.trim();
    let since = Duration::from_secs(written.unsigned_abs());
    Some(Commit {
        id,
        parents,
        author,
        time: if written < 0 {
            UNIX_EPOCH.checked_sub(since)
        } else {
            UNIX_EPOCH.checked_add(since)
        }
        .unwrap_or(UNIX_EPOCH),
        summary: message.lines().next().unwrap_or_default().trim().to_owned(),
        message: message.replace("\r\n", "\n"),
        committed: committed.unwrap_or(written),
    })
}

/// Who and when, of `Name <mail> 1700000000 +0900`.
fn signed(line: &[u8]) -> (String, i64) {
    let line = String::from_utf8_lossy(line);
    let (name, rest) = line.split_once('<').unwrap_or((&line, ""));
    let time = rest
        .rsplit_once('>')
        .and_then(|(_, when)| when.split_whitespace().next()?.parse().ok());
    (name.trim().to_owned(), time.unwrap_or_default())
}
