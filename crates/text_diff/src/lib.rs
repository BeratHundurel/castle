#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffRow {
    pub old: Option<String>,
    pub new: Option<String>,
}

impl DiffRow {
    pub fn is_changed(&self) -> bool {
        self.old != self.new
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeOutcome {
    pub content: String,
    pub has_conflicts: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Edit {
    start: usize,
    end: usize,
    replacement: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Operation {
    Equal(String),
    Delete(String),
    Insert(String),
}

const MAX_DIFF_CELLS: usize = 2_000_000;

pub fn diff(old: &str, new: &str) -> Vec<DiffRow> {
    let old_lines = lines(old);
    let new_lines = lines(new);
    let cells = old_lines
        .len()
        .saturating_add(1)
        .saturating_mul(new_lines.len().saturating_add(1));
    if cells > MAX_DIFF_CELLS {
        return vec![
            DiffRow {
                old: Some(old.to_string()),
                new: None,
            },
            DiffRow {
                old: None,
                new: Some(new.to_string()),
            },
        ];
    }
    let operations = diff_operations(&old_lines, &new_lines);
    let mut rows = Vec::with_capacity(operations.len());
    for operation in operations {
        match operation {
            Operation::Equal(line) => rows.push(DiffRow {
                old: Some(line.clone()),
                new: Some(line),
            }),
            Operation::Delete(line) => rows.push(DiffRow {
                old: Some(line),
                new: None,
            }),
            Operation::Insert(line) => rows.push(DiffRow {
                old: None,
                new: Some(line),
            }),
        }
    }
    rows
}

pub fn merge_three_way(base: &str, local: &str, external: &str) -> MergeOutcome {
    let base_lines = lines(base);
    let local_edits = edits(&base_lines, &lines(local));
    let external_edits = edits(&base_lines, &lines(external));
    let mut merged_edits = Vec::new();
    let mut consumed_local = vec![false; local_edits.len()];
    let mut consumed_external = vec![false; external_edits.len()];
    let mut has_conflicts = false;

    for (external_index, external_edit) in external_edits.iter().enumerate() {
        if consumed_external[external_index] {
            continue;
        }
        let overlapping = local_edits
            .iter()
            .enumerate()
            .filter(|(index, local_edit)| {
                !consumed_local[*index] && edits_overlap(local_edit, external_edit)
            })
            .collect::<Vec<_>>();

        if overlapping.is_empty() {
            merged_edits.push(external_edit.clone());
            consumed_external[external_index] = true;
            continue;
        }

        if overlapping.len() == 1 && overlapping[0].1 == external_edit {
            consumed_local[overlapping[0].0] = true;
            consumed_external[external_index] = true;
            merged_edits.push(external_edit.clone());
            continue;
        }

        has_conflicts = true;
        let mut local_indexes = overlapping
            .iter()
            .map(|(index, _)| *index)
            .collect::<Vec<_>>();
        let mut group_local = overlapping
            .iter()
            .map(|(_, edit)| (*edit).clone())
            .collect::<Vec<_>>();
        let mut group_external = vec![external_edit.clone()];
        let mut start = external_edit.start;
        let mut end = external_edit.end;
        let mut changed = true;
        while changed {
            changed = false;
            for (index, local_edit) in local_edits.iter().enumerate() {
                if !consumed_local[index]
                    && !local_indexes.contains(&index)
                    && group_external
                        .iter()
                        .any(|edit| edits_overlap(local_edit, edit))
                {
                    start = start.min(local_edit.start);
                    end = end.max(local_edit.end);
                    local_indexes.push(index);
                    group_local.push(local_edit.clone());
                    changed = true;
                }
            }
            for (index, other_external) in external_edits.iter().enumerate() {
                if !consumed_external[index]
                    && index != external_index
                    && !group_external.contains(other_external)
                    && group_local
                        .iter()
                        .any(|edit| edits_overlap(other_external, edit))
                {
                    start = start.min(other_external.start);
                    end = end.max(other_external.end);
                    group_external.push(other_external.clone());
                    consumed_external[index] = true;
                    changed = true;
                }
            }
        }

        for index in local_indexes {
            consumed_local[index] = true;
        }
        for edit in &group_external {
            if let Some(index) = external_edits
                .iter()
                .position(|candidate| candidate == edit)
            {
                consumed_external[index] = true;
            }
        }

        let local_version = apply_region(&base_lines, start, end, &group_local);
        let external_version = apply_region(&base_lines, start, end, &group_external);
        let mut marker_content = String::from("<<<<<<< LOCAL\n");
        marker_content.push_str(&local_version.concat());
        if !local_version
            .last()
            .is_some_and(|line| line.ends_with('\n'))
        {
            marker_content.push('\n');
        }
        marker_content.push_str("=======\n");
        marker_content.push_str(&external_version.concat());
        if !external_version
            .last()
            .is_some_and(|line| line.ends_with('\n'))
        {
            marker_content.push('\n');
        }
        marker_content.push_str(">>>>>>> EXTERNAL\n");
        merged_edits.push(Edit {
            start,
            end,
            replacement: vec![marker_content],
        });
    }

    for (index, edit) in local_edits.into_iter().enumerate() {
        if !consumed_local[index] {
            merged_edits.push(edit);
        }
    }
    for (index, edit) in external_edits.into_iter().enumerate() {
        if !consumed_external[index] {
            merged_edits.push(edit);
        }
    }

    merged_edits.sort_by_key(|edit| (edit.start, edit.end));
    MergeOutcome {
        content: apply_edits(&base_lines, &merged_edits),
        has_conflicts,
    }
}

fn lines(content: &str) -> Vec<String> {
    content.split_inclusive('\n').map(str::to_string).collect()
}

fn diff_operations(old: &[String], new: &[String]) -> Vec<Operation> {
    let cells = old
        .len()
        .saturating_add(1)
        .saturating_mul(new.len().saturating_add(1));
    if cells > MAX_DIFF_CELLS {
        let mut result = old
            .iter()
            .cloned()
            .map(Operation::Delete)
            .collect::<Vec<_>>();
        result.extend(new.iter().cloned().map(Operation::Insert));
        return result;
    }

    let width = new.len() + 1;
    let mut lcs = vec![0u32; cells];
    for old_index in (0..old.len()).rev() {
        for new_index in (0..new.len()).rev() {
            let cell = old_index * width + new_index;
            lcs[cell] = if old[old_index] == new[new_index] {
                lcs[(old_index + 1) * width + new_index + 1].saturating_add(1)
            } else {
                lcs[(old_index + 1) * width + new_index].max(lcs[old_index * width + new_index + 1])
            };
        }
    }

    let mut operations = Vec::new();
    let (mut old_index, mut new_index) = (0usize, 0usize);
    while old_index < old.len() || new_index < new.len() {
        if old_index < old.len() && new_index < new.len() && old[old_index] == new[new_index] {
            operations.push(Operation::Equal(old[old_index].clone()));
            old_index += 1;
            new_index += 1;
        } else if new_index < new.len()
            && (old_index == old.len()
                || lcs[old_index * width + new_index + 1]
                    > lcs[(old_index + 1) * width + new_index])
        {
            operations.push(Operation::Insert(new[new_index].clone()));
            new_index += 1;
        } else if old_index < old.len() {
            operations.push(Operation::Delete(old[old_index].clone()));
            old_index += 1;
        }
    }
    operations
}

fn edits(base: &[String], variant: &[String]) -> Vec<Edit> {
    let cells = base
        .len()
        .saturating_add(1)
        .saturating_mul(variant.len().saturating_add(1));
    if cells > MAX_DIFF_CELLS {
        return vec![Edit {
            start: 0,
            end: base.len(),
            replacement: variant.to_vec(),
        }];
    }
    let mut result = Vec::new();
    let mut base_index = 0usize;
    let mut current: Option<Edit> = None;
    for operation in diff_operations(base, variant) {
        match operation {
            Operation::Equal(_) => {
                if let Some(edit) = current.take() {
                    result.push(edit);
                }
                base_index += 1;
            }
            Operation::Delete(_) => {
                let edit = current.get_or_insert_with(|| Edit {
                    start: base_index,
                    end: base_index,
                    replacement: Vec::new(),
                });
                edit.end += 1;
                base_index += 1;
            }
            Operation::Insert(line) => {
                current
                    .get_or_insert_with(|| Edit {
                        start: base_index,
                        end: base_index,
                        replacement: Vec::new(),
                    })
                    .replacement
                    .push(line);
            }
        }
    }
    if let Some(edit) = current {
        result.push(edit);
    }
    result
}

fn edits_overlap(left: &Edit, right: &Edit) -> bool {
    if left.start == left.end && right.start == right.end {
        return left.start == right.start;
    }
    if left.start == left.end {
        return right.start <= left.start && left.start < right.end;
    }
    if right.start == right.end {
        return left.start <= right.start && right.start < left.end;
    }
    left.start < right.end && right.start < left.end
}

fn apply_region(base: &[String], start: usize, end: usize, edits: &[Edit]) -> Vec<String> {
    let mut result = Vec::new();
    let mut cursor = start;
    let mut ordered = edits.to_vec();
    ordered.sort_by_key(|edit| (edit.start, edit.end));
    for edit in ordered {
        if edit.start < cursor || edit.start > end {
            continue;
        }
        result.extend(base[cursor..edit.start].iter().cloned());
        result.extend(edit.replacement);
        cursor = edit.end;
    }
    result.extend(base[cursor..end].iter().cloned());
    result
}

fn apply_edits(base: &[String], edits: &[Edit]) -> String {
    let mut result = String::new();
    let mut cursor = 0usize;
    for edit in edits {
        if edit.start < cursor || edit.start > base.len() {
            continue;
        }
        result.push_str(&base[cursor..edit.start].concat());
        result.push_str(&edit.replacement.concat());
        cursor = edit.end;
    }
    result.push_str(&base[cursor..].concat());
    result
}

#[cfg(test)]
mod tests {
    use super::{diff, merge_three_way};

    #[test]
    fn diff_marks_added_removed_and_unchanged_lines() {
        let rows = diff("same\nold\n", "same\nnew\nadded\n");

        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].old.as_deref(), Some("same\n"));
        assert_eq!(rows[0].new.as_deref(), Some("same\n"));
        assert_eq!(rows[1].old.as_deref(), Some("old\n"));
        assert_eq!(rows[1].new, None);
        assert_eq!(rows[2].old, None);
        assert_eq!(rows[2].new.as_deref(), Some("new\n"));
        assert_eq!(rows[3].old, None);
        assert_eq!(rows[3].new.as_deref(), Some("added\n"));
    }

    #[test]
    fn merge_combines_non_overlapping_edits() {
        let merged = merge_three_way(
            "first\nsecond\nthird\n",
            "local\nsecond\nthird\n",
            "first\nsecond\nexternal\n",
        );

        assert!(!merged.has_conflicts);
        assert_eq!(merged.content, "local\nsecond\nexternal\n");
    }

    #[test]
    fn merge_marks_overlapping_edits_for_manual_resolution() {
        let merged = merge_three_way("one\ntwo\n", "local\ntwo\n", "external\ntwo\n");

        assert!(merged.has_conflicts);
        assert_eq!(
            merged.content,
            "<<<<<<< LOCAL\nlocal\n=======\nexternal\n>>>>>>> EXTERNAL\ntwo\n"
        );
    }

    #[test]
    fn merge_accepts_identical_edits_without_conflict_markers() {
        let merged = merge_three_way("one\ntwo\n", "updated\ntwo\n", "updated\ntwo\n");

        assert!(!merged.has_conflicts);
        assert_eq!(merged.content, "updated\ntwo\n");
    }
}
