//! Pure-Rust Myers unified diff formatter with bounded edit distance (`V5`).

const MAX_DIFF_LINES: usize = 200;
const CONTEXT_LINES: usize = 3;
const MAX_EDIT_DIST: usize = 1024;
const MAX_TOTAL_LINES: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffOp<'a> {
    Eq(&'a str),
    Del(&'a str),
    Add(&'a str),
}

/// Produce a compact unified diff using Myers `O((N+M)D)` with common prefix/suffix stripping.
pub(crate) fn format_unified_diff(
    left_label: &str,
    left: &str,
    right_label: &str,
    right: &str,
) -> String {
    let a: Vec<&str> = left.lines().collect();
    let b: Vec<&str> = right.lines().collect();
    let mut out = format!("--- {left_label}\n+++ {right_label}\n");

    if a == b {
        out.push_str("(files are identical)\n");
        return out;
    }
    if a.len() + b.len() > MAX_TOTAL_LINES {
        out.push_str(&format!(
            "… diff skipped ({} + {} lines exceeds {MAX_TOTAL_LINES}-line limit)\n",
            a.len(),
            b.len()
        ));
        return out;
    }

    let prefix = a
        .iter()
        .zip(b.iter())
        .take_while(|(la, rb)| la == rb)
        .count();
    let max_suffix = a.len().min(b.len()).saturating_sub(prefix);
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(la, rb)| la == rb)
        .count();

    let am = &a[prefix..a.len() - suffix];
    let bm = &b[prefix..b.len() - suffix];
    let Some(mid_ops) = myers_ops(am, bm) else {
        out.push_str(&format!(
            "… diff too large to align (edit distance > {MAX_EDIT_DIST})\n"
        ));
        return out;
    };

    let mut ops = Vec::with_capacity(prefix + mid_ops.len() + suffix);
    ops.extend(a[..prefix].iter().copied().map(DiffOp::Eq));
    ops.extend(mid_ops);
    ops.extend(a[a.len() - suffix..].iter().copied().map(DiffOp::Eq));

    write_hunks(&mut out, &ops);
    out
}

fn myers_ops<'a>(am: &[&'a str], bm: &[&'a str]) -> Option<Vec<DiffOp<'a>>> {
    let n = am.len();
    let m = bm.len();
    if n == 0 {
        return Some(bm.iter().copied().map(DiffOp::Add).collect());
    }
    if m == 0 {
        return Some(am.iter().copied().map(DiffOp::Del).collect());
    }

    let limit = (n + m).min(MAX_EDIT_DIST);
    let off = limit;
    let mut v = vec![0_isize; 2 * limit + 1];
    let mut trace: Vec<(usize, Vec<isize>)> = Vec::with_capacity(limit.min(64) + 1);
    let mut found = None;

    'outer: for d in 0..=limit {
        trace.push((d, v[off - d..=off + d].to_vec()));
        let mut k = -(d as isize);
        while k <= d as isize {
            let idx = (k + off as isize) as usize;
            let mut x =
                if k == -(d as isize) || (k != d as isize && v[idx - 1] < v[idx + 1]) {
                    v[idx + 1]
                } else {
                    v[idx - 1] + 1
                };
            let mut y = x - k;
            while (x as usize) < n && (y as usize) < m && am[x as usize] == bm[y as usize] {
                x += 1;
                y += 1;
            }
            v[idx] = x;
            if x as usize >= n && y as usize >= m {
                found = Some(d);
                break 'outer;
            }
            k += 2;
        }
    }

    let d_final = found?;
    Some(backtrack_myers(am, bm, &trace, d_final))
}

fn backtrack_myers<'a>(
    am: &[&'a str],
    bm: &[&'a str],
    trace: &[(usize, Vec<isize>)],
    d_final: usize,
) -> Vec<DiffOp<'a>> {
    let mut x = am.len() as isize;
    let mut y = bm.len() as isize;
    let mut ops = Vec::new();
    for d in (0..=d_final).rev() {
        let (td, ref slice) = trace[d];
        let v_at = |kk: isize| slice[(kk + td as isize) as usize];
        let k = x - y;
        let prev_k = if d == 0 {
            0
        } else if k == -(d as isize) || (k != d as isize && v_at(k - 1) < v_at(k + 1)) {
            k + 1
        } else {
            k - 1
        };
        let prev_x = if d == 0 { 0 } else { v_at(prev_k) };
        let prev_y = if d == 0 { 0 } else { prev_x - prev_k };
        while x > prev_x && y > prev_y {
            ops.push(DiffOp::Eq(am[(x - 1) as usize]));
            x -= 1;
            y -= 1;
        }
        if d > 0 {
            if x == prev_x {
                ops.push(DiffOp::Add(bm[(y - 1) as usize]));
            } else {
                ops.push(DiffOp::Del(am[(x - 1) as usize]));
            }
            x = prev_x;
            y = prev_y;
        }
    }
    ops.reverse();
    ops
}

fn write_hunks(out: &mut String, ops: &[DiffOp<'_>]) {
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(i, op)| (!matches!(op, DiffOp::Eq(_))).then_some(i))
        .collect();
    if changed.is_empty() {
        out.push_str("(files are identical)\n");
        return;
    }

    // Track 1-based line coordinates before each op.
    let mut line_a = vec![1_usize; ops.len() + 1];
    let mut line_b = vec![1_usize; ops.len() + 1];
    for (i, op) in ops.iter().enumerate() {
        line_a[i + 1] = line_a[i] + usize::from(!matches!(op, DiffOp::Add(_)));
        line_b[i + 1] = line_b[i] + usize::from(!matches!(op, DiffOp::Del(_)));
    }

    let mut shown = 0_usize;
    let mut g = 0_usize;
    while g < changed.len() {
        let start_chg = changed[g];
        let mut end_chg = start_chg;
        while g + 1 < changed.len() && changed[g + 1] <= end_chg + 2 * CONTEXT_LINES + 1 {
            g += 1;
            end_chg = changed[g];
        }
        g += 1;

        let h_start = start_chg.saturating_sub(CONTEXT_LINES);
        let h_end = (end_chg + CONTEXT_LINES + 1).min(ops.len());
        let len_a = line_a[h_end] - line_a[h_start];
        let len_b = line_b[h_end] - line_b[h_start];
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            line_a[h_start], len_a, line_b[h_start], len_b
        ));
        for op in &ops[h_start..h_end] {
            if shown >= MAX_DIFF_LINES {
                out.push_str(&format!(
                    "… diff truncated ({} changed lines total)\n",
                    changed.len()
                ));
                return;
            }
            match op {
                DiffOp::Eq(s) => out.push_str(&format!(" {s}\n")),
                DiffOp::Del(s) => out.push_str(&format!("-{s}\n")),
                DiffOp::Add(s) => out.push_str(&format!("+{s}\n")),
            }
            shown += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_files_report_no_diff() {
        let d = format_unified_diff("a.txt", "one\ntwo\nthree", "b.txt", "one\ntwo\nthree");
        assert!(d.contains("(files are identical)"));
    }

    #[test]
    fn insert_at_top_keeps_following_lines_as_context() {
        let left = "alpha\nbeta\ngamma\ndelta\nepsilon\n";
        let right = "header\nalpha\nbeta\ngamma\ndelta\nepsilon\n";
        let d = format_unified_diff("l", left, "r", right);
        assert!(d.contains("+header\n"));
        assert!(d.contains(" alpha\n"));
        assert!(d.contains(" beta\n"));
        assert!(!d.contains("-alpha\n"));
    }

    #[test]
    fn produces_multiple_hunks_for_distant_changes() {
        let mut a_lines: Vec<String> = (1..=20).map(|i| format!("line-{i}")).collect();
        let mut b_lines = a_lines.clone();
        b_lines[1] = "line-2-changed".into();
        b_lines[18] = "line-19-changed".into();
        a_lines.push(String::new());
        b_lines.push(String::new());
        let d = format_unified_diff("a", &a_lines.join("\n"), "b", &b_lines.join("\n"));
        assert_eq!(d.matches("@@ ").count(), 2);
        assert!(d.contains("-line-2\n+line-2-changed\n"));
        assert!(d.contains("-line-19\n+line-19-changed\n"));
    }

    #[test]
    fn delete_in_middle_only_marks_removed_line() {
        let d = format_unified_diff("a", "1\n2\n3\n4\n", "b", "1\n3\n4\n");
        assert!(d.contains("-2\n"));
        assert!(d.contains(" 1\n"));
        assert!(d.contains(" 3\n"));
        assert!(!d.contains("+3\n"));
    }

    #[test]
    fn gracefully_limits_huge_edit_distance() {
        let left: String = (0..1200).map(|i| format!("a{i}\n")).collect();
        let right: String = (0..1200).map(|i| format!("b{i}\n")).collect();
        let d = format_unified_diff("a", &left, "b", &right);
        assert!(d.contains("diff too large to align"));
    }
}
