//! Layout helpers: headings, word wrapping and two-column lists.

use crate::Options;

/// Widest left column before the description moves to its own line.
const MAX_LEFT: usize = 32;

/// Appends a section heading.
pub(crate) fn heading(out: &mut String, title: &str, options: &Options) {
    if !out.is_empty() {
        out.push('\n');
    }
    if options.color {
        out.push_str("\x1b[1m");
        out.push_str(title);
        out.push_str("\x1b[0m\n");
    } else {
        out.push_str(title);
        out.push('\n');
    }
}

/// Appends `text` wrapped to the width, every line indented by `indent` spaces.
pub(crate) fn paragraph(out: &mut String, text: &str, indent: usize, options: &Options) {
    for line in text.lines() {
        if line.trim().is_empty() {
            out.push('\n');
            continue;
        }
        for wrapped in wrap(line, options.width.saturating_sub(indent)) {
            push_indent(out, indent);
            out.push_str(&wrapped);
            out.push('\n');
        }
    }
}

/// The left column width for `rows`: the widest left text up to a cap.
pub(crate) fn left_width<'r>(rows: impl IntoIterator<Item = &'r (String, String)>) -> usize {
    rows.into_iter()
        .map(|(left, _)| width(left))
        .filter(|&w| w <= MAX_LEFT)
        .max()
        .unwrap_or(0)
}

/// Appends rows of `left` and `right`, the right column aligned and wrapped.
pub(crate) fn columns(out: &mut String, rows: &[(String, String)], options: &Options) {
    columns_at(out, rows, left_width(rows), options);
}

/// [`columns`] with a given left column width, to align several lists.
pub(crate) fn columns_at(
    out: &mut String,
    rows: &[(String, String)],
    left_width: usize,
    options: &Options,
) {
    let right_start = 2 + left_width + 2;
    let right_width = options.width.saturating_sub(right_start).max(20);
    for (left, right) in rows {
        push_indent(out, 2);
        out.push_str(left);
        let mut lines = wrap(right, right_width).into_iter();
        if width(left) > left_width {
            out.push('\n');
            for line in lines {
                push_indent(out, right_start);
                out.push_str(&line);
                out.push('\n');
            }
            continue;
        }
        match lines.next() {
            Some(first) => {
                push_indent(out, left_width - width(left) + 2);
                out.push_str(&first);
                out.push('\n');
            }
            None => out.push('\n'),
        }
        for line in lines {
            push_indent(out, right_start);
            out.push_str(&line);
            out.push('\n');
        }
    }
}

/// Appends a command line indented by `indent`, continuation lines indented two more.
pub(crate) fn command_line(out: &mut String, text: &str, indent: usize, options: &Options) {
    let max = options.width.saturating_sub(indent + 2);
    for (i, line) in wrap(text, max).iter().enumerate() {
        push_indent(out, if i == 0 { indent } else { indent + 2 });
        out.push_str(line);
        out.push('\n');
    }
}

/// Splits `text` into lines of at most `max` characters at spaces. A word longer than `max`
/// gets a line of its own.
pub(crate) fn wrap(text: &str, max: usize) -> Vec<String> {
    let max = max.max(1);
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        if !line.is_empty() && width(&line) + 1 + width(word) > max {
            lines.push(std::mem::take(&mut line));
        }
        if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Display width, counted in characters.
pub(crate) fn width(text: &str) -> usize {
    text.chars().count()
}

fn push_indent(out: &mut String, n: usize) {
    out.extend(std::iter::repeat_n(' ', n));
}

#[cfg(test)]
mod tests {
    use super::wrap;

    #[test]
    fn wraps_at_spaces() {
        assert_eq!(wrap("one two three four", 9), ["one two", "three", "four"]);
        assert_eq!(wrap("a verylongword b", 4), ["a", "verylongword", "b"]);
        assert_eq!(wrap("   ", 10), Vec::<String>::new());
    }
}
