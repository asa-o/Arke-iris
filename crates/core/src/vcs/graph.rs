// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Where the lines between commits run: the graph beside a history.
//!
//! Each commit has a row, and lines run through the rows from a commit down to its parents. A line
//! keeps to its column until one left of it ends; then it moves over, so the graph stays narrow.

use std::sync::Arc;

use super::history::{Commit, CommitId};

/// How a line crosses a row. Columns count from the left, at the row's top or bottom edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Course {
    /// Past the row's commit, from a column at the top to one at the bottom.
    Past(usize, usize),
    /// From a column at the top to the row's commit, which it ends at.
    Into(usize),
    /// From the row's commit to a column at the bottom, toward a parent.
    From(usize),
}

/// A line in a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// Where it runs.
    pub course: Course,
    /// Which color it has: 0 for the line the branch itself follows, others by number.
    pub color: usize,
}

/// What is drawn beside a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The commit's column.
    pub column: usize,
    /// Its color, as [`Line::color`].
    pub color: usize,
    /// The lines in the row.
    pub lines: Vec<Line>,
    /// How many columns the row has.
    pub width: usize,
}

impl Row {
    /// The lines that leave the row at its bottom, straight on through a row put in below it.
    pub fn below(&self) -> Vec<Line> {
        let mut lines: Vec<Line> = Vec::new();
        for line in &self.lines {
            let (Course::Past(_, at) | Course::From(at)) = line.course else {
                continue;
            };
            let course = Course::Past(at, at);
            // A merge can meet a line that is on its way there already.
            if lines.iter().all(|line| line.course != course) {
                lines.push(Line {
                    course,
                    color: line.color,
                });
            }
        }
        lines
    }
}

/// The rows of `commits`, each of which comes before its parents. A line to a parent that isn't
/// among them runs on to the end.
pub fn rows(commits: &[Arc<Commit>]) -> Vec<Row> {
    // The lines at the bottom of the row before: the commit each leads to, and its color.
    let mut lanes: Vec<(CommitId, usize)> = Vec::new();
    let mut colors = 0;
    commits
        .iter()
        .map(|commit| {
            let found = lanes.iter().position(|(to, _)| *to == commit.id);
            let column = found.unwrap_or(lanes.len());
            let color = found.map_or_else(
                || {
                    // The first commit starts the branch's own line.
                    let color = colors;
                    colors += 1;
                    color
                },
                |at| lanes[at].1,
            );
            let above = lanes.len();
            let mut courses = Vec::new();
            let mut below = Vec::new();
            let mut parents = commit.parents.iter();
            // The line goes on to the first parent, in the same column if none left of it ends.
            let mut follow = |below: &mut Vec<(CommitId, usize)>, courses: &mut Vec<Line>| {
                if let Some(parent) = parents.next() {
                    let course = Course::From(below.len());
                    courses.push(Line { course, color });
                    below.push((*parent, color));
                }
            };
            for (at, (to, of)) in lanes.iter().copied().enumerate() {
                let course = if to == commit.id {
                    Course::Into(at)
                } else {
                    Course::Past(at, below.len())
                };
                courses.push(Line { course, color: of });
                if to != commit.id {
                    below.push((to, of));
                } else if at == column {
                    follow(&mut below, &mut courses);
                }
            }
            if found.is_none() {
                follow(&mut below, &mut courses);
            }
            // What was merged: a line already on its way there is met, or a new one starts.
            for parent in commit.parents.iter().skip(1) {
                let on_its_way = below.iter().position(|(to, _)| to == parent);
                let at = on_its_way.unwrap_or_else(|| {
                    below.push((*parent, colors));
                    colors += 1;
                    below.len() - 1
                });
                courses.push(Line {
                    course: Course::From(at),
                    color: below[at].1,
                });
            }
            let width = above.max(below.len()).max(column + 1);
            lanes = below;
            Row {
                column,
                color,
                lines: courses,
                width,
            }
        })
        .collect()
}
